//! Waking the interface up from another thread: what the background work (ssh, databases, downloads,
//! the resources' reader…) holds to ask for a redraw, without knowing which toolkit draws the window.

use std::sync::Arc;
use std::time::Duration;

/// Asks the window to draw again, now or after a while. Cheap to clone; the default one does nothing
/// (tests, work with no window).
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn(Option<Duration>) + Send + Sync>);

impl Waker {
    pub fn new(wake: impl Fn(Option<Duration>) + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake))
    }

    pub fn request_repaint(&self) {
        (self.0)(None)
    }

    pub fn request_repaint_after(&self, after: Duration) {
        (self.0)(Some(after))
    }
}

impl Default for Waker {
    fn default() -> Self {
        Self::new(|_| {})
    }
}

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Waker")
    }
}

impl From<&egui::Context> for Waker {
    fn from(ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        Self::new(move |after| match after {
            Some(after) => ctx.request_repaint_after(after),
            None => ctx.request_repaint(),
        })
    }
}

impl From<egui::Context> for Waker {
    fn from(ctx: egui::Context) -> Self {
        Self::from(&ctx)
    }
}
