//! Sound for playback: each clip's sound and each music item is decoded by its own FFmpeg pipe (started just
//! before it is needed) and mixed with its volume and fades in the output callback. The output's position is
//! the playback clock, so pictures follow the sound.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cr_core::ffmpeg;
use cr_core::project::gain_at;
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One thing to hear: `dur` seconds of `path` from `src_in`, placed at `at` on the timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub path: String,
    pub src_in: f64,
    pub at: f64,
    pub dur: f64,
    /// Up to 2 (200%), like the render.
    pub volume: f64,
    pub fade_in: f64,
    pub fade_out: f64,
}

struct Voice {
    src: Source,
    /// Timeline time of the first sample in the decoded stream.
    t0: f64,
    buf: Arc<Mutex<VecDeque<f32>>>,
    started: bool,
    child: Arc<Mutex<Option<Child>>>,
    /// Samples (per channel) taken so far.
    taken: u64,
}

struct Mix {
    voices: Vec<Voice>,
    /// Timeline time at sample 0.
    t0: f64,
    /// Timeline seconds per second heard (the pitch stays the same).
    speed: f64,
    playing: bool,
}

pub struct Audio {
    stream: Option<cpal::Stream>,
    rate: u32,
    mix: Arc<Mutex<Mix>>,
    /// Frames output since play().
    pos: Arc<AtomicU64>,
    feeder_stop: Arc<AtomicBool>,
    pub failed: Option<String>,
    ff: String,
    /// The sound device went away (headphones unplugged, say).
    lost: Arc<AtomicBool>,
    /// The last position seen and when it last moved, to notice a device that has stalled.
    seen: Mutex<(u64, Instant)>,
}

const CH: usize = 2;

impl Audio {
    pub fn new() -> Audio {
        Audio {
            stream: None,
            rate: 48000,
            mix: Arc::new(Mutex::new(Mix { voices: vec![], t0: 0.0, speed: 1.0, playing: false })),
            pos: Arc::new(AtomicU64::new(0)),
            feeder_stop: Arc::new(AtomicBool::new(true)),
            failed: None,
            ff: String::new(),
            lost: Arc::new(AtomicBool::new(false)),
            seen: Mutex::new((0, Instant::now())),
        }
    }

    fn ensure_stream(&mut self) -> bool {
        // Open the device afresh after it was lost: the default one may be another by now.
        if self.lost.swap(false, Ordering::SeqCst) {
            self.stream = None;
        }
        if self.stream.is_some() {
            return true;
        }
        self.failed = None;
        let r = (|| -> Result<(cpal::Stream, u32), String> {
            let host = cpal::default_host();
            let dev = host.default_output_device().ok_or("No sound output device.")?;
            let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
            if cfg.sample_format() != cpal::SampleFormat::F32 {
                return Err("The sound device does not take float samples.".into());
            }
            let rate = cfg.sample_rate().0;
            let chans = cfg.channels() as usize;
            let (mix, pos, lost) = (self.mix.clone(), self.pos.clone(), self.lost.clone());
            let s = dev
                .build_output_stream(
                    &cfg.into(),
                    move |data: &mut [f32], _| fill(data, chans, rate, &mix, &pos),
                    move |_| lost.store(true, Ordering::SeqCst),
                    None,
                )
                .map_err(|e| e.to_string())?;
            Ok((s, rate))
        })();
        match r {
            Ok((s, rate)) => {
                self.stream = Some(s);
                self.rate = rate;
                true
            }
            Err(e) => {
                self.failed = Some(e);
                false
            }
        }
    }

    /// Starts playing the sources from timeline time `t`.
    pub fn play(&mut self, ff: &str, t: f64, sources: Vec<Source>) {
        self.play_at(ff, t, 1.0, sources);
    }

    /// Like [`Audio::play`], faster or slower (0.25 to 4) without changing the pitch.
    pub fn play_at(&mut self, ff: &str, t: f64, speed: f64, sources: Vec<Source>) {
        self.stop();
        self.ff = ff.to_string();
        if !self.ensure_stream() {
            return;
        }
        {
            let mut m = self.mix.lock().unwrap();
            m.t0 = t;
            m.speed = speed;
            m.voices = sources
                .into_iter()
                .filter(|s| s.at + s.dur > t + 0.01 && s.dur > 0.0)
                .map(|src| Voice { t0: src.at.max(t), src, buf: Default::default(), started: false, child: Default::default(), taken: 0 })
                .collect();
            m.playing = true;
        }
        self.pos.store(0, Ordering::SeqCst);
        *self.seen.lock().unwrap() = (0, Instant::now());
        // The feeder starts each source's decoder shortly before it is heard.
        let stop = Arc::new(AtomicBool::new(false));
        self.feeder_stop = stop.clone();
        let (mix, pos, rate, ff) = (self.mix.clone(), self.pos.clone(), self.rate, self.ff.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let now = {
                    let m = mix.lock().unwrap();
                    m.t0 + pos.load(Ordering::SeqCst) as f64 / rate as f64 * speed
                };
                let mut m = mix.lock().unwrap();
                for v in &mut m.voices {
                    if !v.started && v.t0 - now < 2.0 * speed {
                        v.started = true;
                        start_decoder(&ff, v, rate, speed, stop.clone());
                    }
                }
                drop(m);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        if let Some(s) = &self.stream {
            let _ = s.play();
        }
    }

    pub fn stop(&mut self) {
        self.feeder_stop.store(true, Ordering::SeqCst);
        let mut m = self.mix.lock().unwrap();
        m.playing = false;
        for v in m.voices.drain(..) {
            if let Some(mut c) = v.child.lock().unwrap().take() {
                let _ = c.kill();
                std::thread::spawn(move || {
                    let _ = c.wait();
                });
            }
        }
        drop(m);
        if let Some(s) = &self.stream {
            let _ = s.pause();
        }
    }

    /// The timeline time being heard now, while playing with sound. None when the sound device has
    /// gone or stalled, so playback carries on by the wall clock instead of freezing.
    pub fn clock(&self) -> Option<f64> {
        let m = self.mix.lock().unwrap();
        if !m.playing || self.stream.is_none() || self.lost.load(Ordering::SeqCst) {
            return None;
        }
        let pos = self.pos.load(Ordering::SeqCst);
        let mut seen = self.seen.lock().unwrap();
        if seen.0 != pos {
            *seen = (pos, Instant::now());
        } else if seen.1.elapsed() > Duration::from_millis(1500) {
            self.lost.store(true, Ordering::SeqCst);
            return None;
        }
        Some(m.t0 + pos as f64 / self.rate as f64 * m.speed)
    }
    /// Drops the output device (when the window is minimised or the tab left).
    pub fn release(&mut self) {
        self.stop();
        self.stream = None;
    }
}

impl Default for Audio {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for Audio {
    fn drop(&mut self) {
        self.stop();
    }
}

/// FFmpeg's tempo filter for `speed`. One filter goes down to half speed, so slower ones are chained.
fn tempo(speed: f64) -> Option<String> {
    if (speed - 1.0).abs() < 1e-6 {
        return None;
    }
    let (mut left, mut parts) = (speed.clamp(0.25, 4.0), vec![]);
    while left < 0.5 {
        parts.push("atempo=0.5".to_string());
        left /= 0.5;
    }
    parts.push(format!("atempo={left:.4}"));
    Some(parts.join(","))
}

fn start_decoder(ff: &str, v: &mut Voice, rate: u32, speed: f64, stop: Arc<AtomicBool>) {
    let skip = (v.t0 - v.src.at).max(0.0);
    let len = v.src.dur - skip;
    if len <= 0.0 {
        return;
    }
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-ss".into(),
        format!("{:.3}", v.src.src_in + skip),
        "-threads".into(),
        "1".into(),
        "-i".into(),
        v.src.path.clone(),
        "-vn".into(),
        "-sn".into(),
        "-t".into(),
        format!("{:.3}", len / speed),
        "-ac".into(),
        "2".into(),
        "-ar".into(),
        rate.to_string(),
        "-f".into(),
        "f32le".into(),
        "-".into(),
    ];
    if let Some(f) = tempo(speed) {
        let at = args.iter().position(|x| x == "-t").unwrap();
        args.splice(at..at, ["-af".to_string(), f]);
    }
    let Ok(mut c) = ffmpeg::command(ff).args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return };
    let mut out = c.stdout.take().unwrap();
    *v.child.lock().unwrap() = Some(c);
    let buf = v.buf.clone();
    let cap = rate as usize * CH * 3; // three seconds ahead at most
    std::thread::spawn(move || {
        let mut chunk = vec![0u8; 16384];
        let mut carry: Vec<u8> = Vec::new();
        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if buf.lock().unwrap().len() > cap {
                std::thread::sleep(Duration::from_millis(30));
                continue;
            }
            let n = match out.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            carry.extend_from_slice(&chunk[..n]);
            let whole = carry.len() / 4 * 4;
            let mut b = buf.lock().unwrap();
            for s in carry[..whole].chunks_exact(4) {
                b.push_back(f32::from_le_bytes([s[0], s[1], s[2], s[3]]));
            }
            drop(b);
            carry.drain(..whole);
        }
    });
}

fn fill(data: &mut [f32], chans: usize, rate: u32, mix: &Mutex<Mix>, pos: &AtomicU64) {
    data.fill(0.0);
    let Ok(mut m) = mix.try_lock() else { return };
    if !m.playing {
        return;
    }
    let frames = data.len() / chans;
    let p0 = pos.load(Ordering::SeqCst);
    let speed = m.speed;
    let t_start = m.t0 + p0 as f64 / rate as f64 * speed;
    for v in &mut m.voices {
        let mut b = v.buf.lock().unwrap();
        for i in 0..frames {
            let t = t_start + i as f64 / rate as f64 * speed;
            if t < v.t0 || t >= v.src.at + v.src.dur {
                continue;
            }
            // Skip what was missed (a late decoder) so sound stays in sync.
            let want = ((t - v.t0) / speed * rate as f64) as u64;
            while v.taken < want && b.len() >= CH {
                b.pop_front();
                b.pop_front();
                v.taken += 1;
            }
            if b.len() < CH {
                continue;
            }
            let (l, r) = (b.pop_front().unwrap(), b.pop_front().unwrap());
            v.taken += 1;
            let g = (v.src.volume * gain_at(v.src.fade_in, v.src.fade_out, t - v.src.at, v.src.dur)) as f32;
            let o = &mut data[i * chans..i * chans + chans];
            if chans == 1 {
                o[0] += (l + r) * 0.5 * g;
            } else {
                o[0] += l * g;
                o[1] += r * g;
            }
        }
    }
    for s in data.iter_mut() {
        *s = s.clamp(-1.0, 1.0);
    }
    if cfg!(feature = "drive") {
        data.fill(0.0); // scripted tests keep time but stay quiet
    }
    pos.store(p0 + frames as u64, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_filters() {
        assert_eq!(tempo(1.0), None);
        assert_eq!(tempo(1.5).unwrap(), "atempo=1.5000");
        assert_eq!(tempo(0.25).unwrap(), "atempo=0.5,atempo=0.5000");
    }

    /// A tone that starts 2 s into a file must be heard at 2 s on the clock at every speed, at its own pitch.
    #[test]
    fn sound_keeps_time_and_pitch_at_every_speed() {
        let Some(ff) = ffmpeg::locate(None).ffmpeg else { return };
        let rate = 48000u32;
        let file = std::env::temp_dir().join(format!("cr-speed-{}.wav", std::process::id()));
        let ok = ffmpeg::command(&ff)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=f=440:r=48000:d=4", "-af", "volume=0:enable='lt(t,2)'"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(ok.success());
        for speed in [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0] {
            let src = Source { path: file.to_string_lossy().into(), src_in: 0.0, at: 0.0, dur: 4.0, volume: 1.0, fade_in: 0.0, fade_out: 0.0 };
            // Starts half a second in, like pressing play part-way through.
            let mut v = Voice { t0: 0.5, src, buf: Default::default(), started: true, child: Default::default(), taken: 0 };
            let stop = Arc::new(AtomicBool::new(false));
            start_decoder(&ff, &mut v, rate, speed, stop.clone());
            let buf = v.buf.clone();
            let mix = Mutex::new(Mix { voices: vec![v], t0: 0.5, speed, playing: true });
            let pos = AtomicU64::new(0);
            let mut heard: Vec<f32> = vec![];
            let total = (3.4 / speed * rate as f64) as usize;
            while heard.len() < total {
                let since = std::time::Instant::now();
                while buf.lock().unwrap().len() < 4800 * CH && since.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                let mut out = vec![0f32; 4800 * CH];
                fill(&mut out, CH, rate, &mix, &pos);
                heard.extend(out.chunks_exact(CH).map(|c| c[0]));
            }
            stop.store(true, Ordering::SeqCst);
            let first = heard.iter().position(|s| s.abs() > 0.03).expect("tone");
            let at = 0.5 + first as f64 / rate as f64 * speed;
            assert!((at - 2.0).abs() < 0.08 * speed.max(1.0), "{speed}x: tone heard at {at:.3} s");
            let from = first + 4800;
            let w = &heard[from..from + 24000];
            let hz = w.windows(2).filter(|p| p[0] < 0.0 && p[1] >= 0.0).count() as f64 * 2.0;
            assert!((hz - 440.0).abs() < 12.0, "{speed}x: {hz} Hz");
        }
        let _ = std::fs::remove_file(&file);
    }
}
