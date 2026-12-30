//! What only Linux needs.

use crate::app::App;
use eframe::egui;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

type Answer = Box<dyn FnOnce(&mut App, &egui::Context) + Send>;

static ANSWER: Mutex<Option<Answer>> = Mutex::new(None);
static OPEN: AtomicBool = AtomicBool::new(false);

/// Shows a dialog and hands its answer to a later frame. The dialog is another program, and
/// waiting for it here would freeze the window.
pub fn ask<T: Send + 'static>(
    ctx: &egui::Context,
    dialog: impl FnOnce() -> Option<T> + Send + 'static,
    then: impl FnOnce(&mut App, T, &egui::Context) + Send + 'static,
) {
    // One at a time.
    if OPEN.swap(true, SeqCst) {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Some(v) = dialog() {
            let then: Answer = Box::new(move |app, ctx| then(app, v, ctx));
            *ANSWER.lock().unwrap_or_else(|e| e.into_inner()) = Some(then);
        }
        OPEN.store(false, SeqCst);
        ctx.request_repaint();
    });
}

/// What to do with the answer of the last dialog, once.
pub fn answer() -> Option<Answer> {
    ANSWER.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// A dialog is on screen.
#[cfg(feature = "script")]
pub fn dialog_open() -> bool {
    OPEN.load(SeqCst)
}

/// Open a file with the program meant for it, or a folder in the file manager.
pub fn show(path: &Path) {
    let mut open = Command::new("xdg-open");
    open.arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Ok(mut child) = open.spawn() {
        // Some systems keep it running as long as the program it started.
        std::thread::spawn(move || child.wait());
    }
}

/// Show the folder a file is in.
pub fn reveal(path: &Path) {
    show(path.parent().unwrap_or(path));
}
