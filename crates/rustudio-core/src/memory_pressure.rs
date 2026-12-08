//! Whether the editor has asked the quality controller to step down
//! because it is over its memory budget.
//!
//! The budget is measured where the platform's memory is readable
//! (src/android/memory.rs); the controller that can act on it lives with the
//! renderer (crates/rustudio-render/src/quality.rs `Automatic`). This is the
//! one word between them: the budget asks, the frame that draws takes the
//! step.

use std::sync::atomic::{AtomicBool, Ordering};

static DOWN: AtomicBool = AtomicBool::new(false);

/// Asks for one step down (the memory budget is over).
pub fn request_down() {
    DOWN.store(true, Ordering::Relaxed);
}

/// Takes the request, if one is outstanding: true once per request.
pub fn take_down() -> bool {
    DOWN.swap(false, Ordering::Relaxed)
}
