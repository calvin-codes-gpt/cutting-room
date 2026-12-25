//! Renders that run in the background of this program.

use crate::edit::{add_render, r3};
use crate::tools::{self, Ctx, Res};
use cr_core::ffmpeg::{self, Out, RenderCanceller, RenderResult};
use cr_core::project::RenderRec;
use cr_core::util::{now_ms, safe_name, shape_of, size_for, uid};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

type Done = Arc<(Mutex<Option<Value>>, Condvar)>;

struct Job {
    path: std::path::PathBuf,
    cancel: RenderCanceller,
    pct: Arc<Mutex<f64>>,
    done: Done,
    t0: Instant,
}
impl Job {
    fn running(&self) -> bool {
        self.done.0.lock().unwrap().is_none()
    }
    /// Waits for the end, up to `secs`; says how it stands.
    fn wait(&self, secs: f64) -> Value {
        let (m, c) = &*self.done;
        let g = c.wait_timeout_while(m.lock().unwrap(), Duration::from_secs_f64(secs), |d| d.is_none()).unwrap().0;
        g.clone().unwrap_or_else(|| {
            let p = *self.pct.lock().unwrap();
            let t = self.t0.elapsed().as_secs_f64();
            json!({ "state": "running", "percent": (p * 100.0).round(), "seconds_left": if p > 0.02 { json!((t / p - t).ceil()) } else { Value::Null } })
        })
    }
}

#[derive(Default)]
pub struct Renders {
    jobs: Mutex<HashMap<String, Arc<Job>>>,
}
impl Renders {
    fn get(&self, a: &Value) -> Result<Arc<Job>, String> {
        let id = a["render"].as_str().unwrap_or("");
        self.jobs.lock().unwrap().get(id).cloned().ok_or_else(|| format!("There is no render \"{id}\" in this session."))
    }
    pub fn stop_all(&self) {
        let v: Vec<Arc<Job>> = self.jobs.lock().unwrap().values().filter(|j| j.running()).cloned().collect();
        for j in &v {
            j.cancel.cancel();
        }
        for j in &v {
            j.wait(5.0);
        }
    }
}

fn reply(id: &str, mut v: Value) -> Res {
    v["render"] = json!(id);
    Ok(v.into())
}
fn secs(a: &Value) -> f64 {
    a["wait_seconds"].as_f64().unwrap_or(45.0)
}

pub fn render(ctx: &Ctx, a: &Value) -> Res {
    let info = ctx.ff()?;
    let (dir, p) = tools::read(a)?;
    let s = &p.edit.settings;
    let (w, h) = match a["height_class"].as_f64() {
        Some(c) => size_for(shape_of(s.w as f64, s.h as f64), c as u32),
        None => (s.w, s.h),
    };
    let quality = a["quality"].as_str().unwrap_or("high");
    let crf = match quality {
        "maximum" => 12.0,
        "very_high" => 15.0,
        "good" => 21.0,
        "smaller" => 24.0,
        "draft" => 28.0,
        _ => 18.0,
    };
    let exports = dir.join("exports");
    // Held until the new render is listed, so two calls at once never pick the same name.
    let mut jobs = ctx.renders.jobs.lock().unwrap();
    // A ".partial" file may also belong to a render running in the app.
    let taken = |f: &std::path::Path| f.exists() || f.with_extension("partial.mp4").exists() || jobs.values().any(|j| j.path == f && j.running());
    let path = match a["name"].as_str() {
        Some(x) => {
            let f = exports.join(format!("{}.mp4", safe_name(x.trim().trim_end_matches(".mp4"))));
            if taken(&f) {
                return Err(format!("{} already exists, or is being rendered. Choose another name.", f.display()));
            }
            f
        }
        None => (p.renders.len() + 1..).map(|n| exports.join(format!("{} v{n}.mp4", safe_name(&p.name)))).find(|f| !taken(f)).unwrap(),
    };
    let preset = if quality == "draft" || s.preset.is_empty() { "veryfast".to_string() } else { s.preset.clone() };
    let out = Out { path: path.to_string_lossy().into_owned(), w: w as f64, h: h as f64, fps: Some(s.fps), crf: Some(crf), preset: Some(preset), abr: Some(s.abr.clone()) };
    let job = cr_core::job::build(&p, &dir, out.clone())?;
    let hash = p.edit_hash();
    let pct = Arc::new(Mutex::new(0.0));
    let done = Done::default();
    let (p2, d2, t0) = (pct.clone(), done.clone(), Instant::now());
    let handle = ffmpeg::render(info, &job, move |x| *p2.lock().unwrap() = x.pct)?;
    let cancel = handle.on_done(move |r: RenderResult| {
        let v = if r.cancelled {
            json!({ "state": "cancelled" })
        } else if !r.ok {
            json!({ "state": "failed", "error": r.error })
        } else {
            let name = std::path::Path::new(&r.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let rec = RenderRec {
                id: format!("r{}", uid()),
                path: r.path.clone(),
                name,
                created: now_ms(),
                duration: r.total,
                w: out.w,
                h: out.h,
                fps: out.fps.unwrap_or(30.0),
                crf: out.crf,
                edit_hash: Some(hash),
                ..Default::default()
            };
            let mut v = json!({ "state": "done", "path": r.path, "duration": r3(r.total), "size": format!("{w}x{h}"), "took_seconds": t0.elapsed().as_secs_f64().ceil() });
            if let Err(e) = add_render(&dir, rec) {
                v["warning"] = json!(format!("The video is finished, but it could not be added to the project's list: {e}"));
            }
            v
        };
        *d2.0.lock().unwrap() = Some(v);
        d2.1.notify_all();
    });
    let id = uid();
    let j = Arc::new(Job { path, cancel, pct, done, t0 });
    jobs.insert(id.clone(), j.clone());
    drop(jobs);
    reply(&id, j.wait(secs(a)))
}

pub fn status(ctx: &Ctx, a: &Value) -> Res {
    let j = ctx.renders.get(a)?;
    reply(a["render"].as_str().unwrap(), j.wait(secs(a)))
}

pub fn cancel(ctx: &Ctx, a: &Value) -> Res {
    let j = ctx.renders.get(a)?;
    if j.running() {
        j.cancel.cancel();
    }
    reply(a["render"].as_str().unwrap(), j.wait(10.0))
}
