//! Showing system dialogs (file pickers, the print panel) safely.
//!
//! On a Mac these run their own event loop until they're closed. Opened from
//! inside the window's drawing code, a window event arriving meanwhile makes
//! winit panic ("tried to handle event while another event is currently being
//! handled") and the app quits. So there, they open once the frame is done.

/// Run `f` on the main thread, outside the window's event handling.
#[cfg(target_os = "macos")]
pub fn after_frame(f: impl FnOnce() + Send + 'static) {
    use objc2_core_foundation::{kCFRunLoopDefaultMode, CFRunLoop};
    let Some(main) = CFRunLoop::main() else { return };
    let f = std::cell::Cell::new(Some(f));
    let block = block2::RcBlock::new(move || {
        if let Some(f) = f.take() {
            f();
        }
    });
    // Safety: called from the main thread (the window's code), the mode is a
    // run loop mode, and the block owns everything it uses.
    unsafe { main.perform_block(kCFRunLoopDefaultMode.map(|m| m.as_ref()), Some(&block)) };
    main.wake_up();
}

/// On Linux another program shows them and is asked over D-Bus, which can
/// happen on any thread but needs an async runtime running beside it.
#[cfg(target_os = "linux")]
pub fn with_runtime<T>(f: impl FnOnce() -> T) -> T {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build();
    let _on = rt.as_ref().ok().map(|r| r.enter());
    f()
}

#[cfg(not(target_os = "linux"))]
pub fn with_runtime<T>(f: impl FnOnce() -> T) -> T {
    f()
}

#[cfg(target_os = "linux")]
pub fn after_frame(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(|| with_runtime(f));
}

/// Elsewhere dialogs can open right away.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn after_frame(f: impl FnOnce() + Send + 'static) {
    f();
}
