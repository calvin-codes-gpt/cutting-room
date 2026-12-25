//! Video through FFmpeg pipes: FFmpeg decodes, frames the picture (fit, fill or blurred copy) and scales it
//! to the exact pixel size it is shown at, then hands over raw BGRA. Nothing is decoded bigger than it is shown,
//! and nothing is kept once it has been shown.

use crate::gfx::Frame;
use cr_core::ffmpeg;
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

/// How a picture of another shape sits in the frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Framing {
    /// fit, fill, blur, or "none" (keep the source's own shape: the output size must match it).
    pub mode: String,
    pub pan_x: f64,
    pub pan_y: f64,
}
impl Framing {
    pub fn fit() -> Self {
        Framing { mode: "fit".into(), pan_x: 0.5, pan_y: 0.5 }
    }
    pub fn none() -> Self {
        Framing { mode: "none".into(), pan_x: 0.5, pan_y: 0.5 }
    }
}

fn even(n: u32) -> u32 {
    (n.max(2) + 1) & !1
}

/// The filter graph that frames any source into w×h (same rules as the render, cheaper filters).
pub fn graph(w: u32, h: u32, f: &Framing) -> String {
    let (w, h) = (even(w), even(h));
    match f.mode.as_str() {
        "fill" => format!(
            "scale={w}:{h}:force_original_aspect_ratio=increase:flags=bilinear,crop={w}:{h}:(iw-ow)*{:.3}:(ih-oh)*{:.3},setsar=1",
            f.pan_x.clamp(0.0, 1.0),
            f.pan_y.clamp(0.0, 1.0)
        ),
        "blur" => {
            let (bw, bh) = (even(w / 8), even(h / 8));
            format!(
                "split=2[bg][fg];[bg]scale={bw}:{bh}:force_original_aspect_ratio=increase,crop={bw}:{bh},boxblur=4:2,lutyuv=y=val*0.82,scale={w}:{h},setsar=1[bb];[fg]scale={w}:{h}:force_original_aspect_ratio=decrease:flags=bilinear,setsar=1[fs];[bb][fs]overlay=(W-w)/2:(H-h)/2"
            )
        }
        "none" => format!("scale={w}:{h}:flags=bilinear,setsar=1"),
        _ => format!("scale={w}:{h}:force_original_aspect_ratio=decrease:flags=bilinear,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1"),
    }
}

fn spawn(ff: &str, args: &[String]) -> Result<Child, String> {
    ffmpeg::command(ff).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("Could not start FFmpeg: {e}"))
}

fn read_frame(out: &mut impl Read, w: u32, h: u32) -> Option<Frame> {
    let mut buf = vec![0u8; (w * h * 4) as usize];
    out.read_exact(&mut buf).ok()?;
    let mut f = Frame::from_bgra(w, h, &buf);
    for p in &mut f.px {
        p[3] = 255;
    }
    Some(f)
}

/// One frame of a video or picture at `t` seconds, framed into w×h.
pub fn still(ff: &str, path: &str, t: f64, w: u32, h: u32, framing: &Framing) -> Result<Frame, String> {
    // Past the end of a video there is no picture: look a little earlier, but only a few times,
    // or a damaged file would start FFmpeg over and over.
    let mut last = Err("FFmpeg gave no picture for that file.".to_string());
    for back in [0.0, 0.5, 1.5, 4.0] {
        if back > 0.0 && t < 0.05 {
            break;
        }
        last = still_at(ff, path, (t - back).max(0.0), w, h, framing);
        if last.is_ok() || t - back <= 0.0 {
            break;
        }
    }
    last
}

fn still_at(ff: &str, path: &str, t: f64, w: u32, h: u32, framing: &Framing) -> Result<Frame, String> {
    let (w, h) = (even(w), even(h));
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
    if t > 0.0 {
        a.extend(["-ss".into(), format!("{:.3}", t)]);
    }
    // Two decode threads and one filter thread: far fewer frame buffers than FFmpeg's default of one per core.
    a.extend(["-threads".into(), "2".into(), "-i".into(), path.into(), "-an".into(), "-sn".into(), "-filter_threads".into(), "1".into(), "-frames:v".into(), "1".into(), "-filter_complex".into(), format!("[0:v]{}[o]", graph(w, h, framing)), "-map".into(), "[o]".into(), "-f".into(), "rawvideo".into(), "-pix_fmt".into(), "bgra".into(), "-".into()]);
    let mut c = spawn(ff, &a)?;
    let mut out = c.stdout.take().unwrap();
    let f = read_frame(&mut out, w, h);
    let _ = c.kill();
    let _ = c.wait();
    f.ok_or_else(|| "FFmpeg gave no picture for that file.".into())
}

/// A picture file decoded at its own size, scaled down so its long side is at most `max` px.
pub fn picture(ff: &str, path: &str, src_w: u32, src_h: u32, max: u32) -> Result<Frame, String> {
    let s = (max as f64 / src_w.max(src_h).max(1) as f64).min(1.0);
    let (w, h) = (((src_w as f64 * s).round() as u32).max(2), ((src_h as f64 * s).round() as u32).max(2));
    still(ff, path, 0.0, w, h, &Framing::none())
}

/// Frames decoded in order from `start` at `fps`, for playback. Dropping it stops FFmpeg.
pub struct Stream {
    rx: Receiver<(f64, Arc<Frame>)>,
    child: Arc<Mutex<Option<Child>>>,
    pub path: String,
    pub w: u32,
    pub h: u32,
    pub framing: Framing,
    /// Source time of the first frame.
    pub start: f64,
    /// Source time of the last frame handed out.
    pub pos: f64,
    pub ended: bool,
    pending: Option<(f64, Arc<Frame>)>,
}

impl Stream {
    pub fn start(ctx: &egui::Context, ff: &str, path: &str, start: f64, fps: f64, w: u32, h: u32, framing: &Framing) -> Result<Stream, String> {
        let (w, h) = (even(w), even(h));
        let fps = if fps > 0.0 { fps } else { 30.0 };
        let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-nostdin".into()];
        if start > 0.0 {
            a.extend(["-ss".into(), format!("{:.3}", start)]);
        }
        a.extend([
            "-threads".into(),
            "2".into(),
            "-i".into(),
            path.into(),
            "-an".into(),
            "-sn".into(),
            "-filter_threads".into(),
            "1".into(),
            "-filter_complex".into(),
            format!("[0:v]fps={},{}[o]", cr_core::util::js_num(fps), graph(w, h, framing)),
            "-map".into(),
            "[o]".into(),
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            "bgra".into(),
            "-".into(),
        ]);
        let mut c = spawn(ff, &a)?;
        let mut out = c.stdout.take().unwrap();
        let child = Arc::new(Mutex::new(Some(c)));
        // A few frames ahead at most: decoding waits while the screen catches up.
        let (tx, rx) = sync_channel::<(f64, Arc<Frame>)>(3);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut n = 0u64;
            while let Some(f) = read_frame(&mut out, w, h) {
                if tx.send((start + n as f64 / fps, Arc::new(f))).is_err() {
                    break;
                }
                n += 1;
                ctx.request_repaint();
            }
        });
        Ok(Stream { rx, child, path: path.into(), w, h, framing: framing.clone(), start, pos: start, ended: false, pending: None })
    }

    /// The newest frame at or before source time `t`, dropping older ones. None when no new frame is due.
    pub fn frame_at(&mut self, t: f64, fps: f64) -> Option<Arc<Frame>> {
        let half = 0.5 / fps.max(1.0);
        let mut best = None;
        loop {
            let next = match self.pending.take() {
                Some(x) => Some(x),
                None => match self.rx.try_recv() {
                    Ok(x) => Some(x),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => {
                        self.ended = true;
                        None
                    }
                },
            };
            match next {
                Some((ft, f)) if ft <= t + half => {
                    self.pos = ft;
                    best = Some(f);
                }
                Some(x) => {
                    self.pending = Some(x);
                    break;
                }
                None => break,
            }
        }
        best
    }
    /// True when the next frame is already decoded (pre-roll is ready).
    pub fn primed(&mut self) -> bool {
        if self.pending.is_none() {
            self.pending = self.rx.try_recv().ok();
        }
        self.pending.is_some()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        }
    }
}

/// Encodes a frame as JPEG through FFmpeg (q 2 is best, 31 worst).
pub fn encode_jpeg(ff: &str, f: &Frame, q: u32) -> Result<Vec<u8>, String> {
    use std::io::Write;
    let a: Vec<String> = [
        "-hide_banner", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", &format!("{}x{}", f.w, f.h), "-i", "-", "-frames:v", "1", "-q:v", &q.to_string(), "-pix_fmt", "yuvj420p", "-f", "image2pipe", "-vcodec", "mjpeg", "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut c = ffmpeg::command(ff).args(&a).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let mut sin = c.stdin.take().unwrap();
    let bytes: Vec<u8> = bytemuck::cast_slice(&f.px).to_vec();
    let w = std::thread::spawn(move || {
        let _ = sin.write_all(&bytes);
    });
    let mut out = Vec::new();
    c.stdout.take().unwrap().read_to_end(&mut out).map_err(|e| e.to_string())?;
    let _ = w.join();
    let _ = c.wait();
    if out.len() < 100 {
        return Err("JPEG encoding failed.".into());
    }
    Ok(out)
}

/// A frame as PNG bytes.
pub fn encode_png(f: &Frame) -> Result<Vec<u8>, String> {
    f.to_pixmap().ok_or("empty picture")?.encode_png().map_err(|e| e.to_string())
}
