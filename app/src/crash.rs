//! What happens when something goes badly wrong: the details go to crash.log in the app's data folder.
//! A background job that fails leaves the app running; a failure in the window itself says so, then closes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static BACKGROUND: AtomicBool = AtomicBool::new(false);

pub fn log_file() -> PathBuf {
    cr_core::settings::user_data().join("crash.log")
}

pub fn install() {
    let main = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let f = log_file();
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // Start again when it has grown past 256 KB.
        let big = std::fs::metadata(&f).is_ok_and(|m| m.len() > 256 * 1024);
        if let Ok(mut o) = std::fs::OpenOptions::new().create(true).write(true).append(!big).truncate(big).open(&f) {
            let _ = writeln!(o, "{} Cutting Room {} {info}\n", cr_core::util::now_ms(), env!("CARGO_PKG_VERSION"));
        }
        if std::thread::current().id() != main {
            BACKGROUND.store(true, Ordering::SeqCst);
        }
    }));
}

/// True once after a background job has crashed.
pub fn background_failure() -> bool {
    BACKGROUND.swap(false, Ordering::SeqCst)
}

/// Runs the window; if it crashes, says so instead of just vanishing.
pub fn guard(f: impl FnOnce()) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err() {
        if !cfg!(feature = "drive") {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Cutting Room")
                .set_description(format!("Something went wrong and Cutting Room has to close. Your project was saved up to about a second ago.\n\nDetails are in {}", log_file().display()))
                .show();
        }
        std::process::exit(1);
    }
}
