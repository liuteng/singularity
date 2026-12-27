//! Exercise AppKit's synchronous key-window callbacks on the real GPUI backend.
#![allow(unexpected_cfgs)] // objc 0.2 macros

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use gpui::{AppContext, EmptyView, WindowOptions};

    // A reentrant mutex deadlock blocks the main thread, including all GPUI timers.
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(15));
        eprintln!("Timed out handling macOS window activation");
        std::process::exit(1);
    });

    gpui_platform::application().run(|cx| {
        let window = cx.open_window(
            WindowOptions {
                focus: false,
                show: false,
                ..Default::default()
            },
            |_, cx| cx.new(|_| EmptyView),
        );
        cx.spawn(async move |cx| {
            let window = window.await.expect("open hidden window");
            window
                .update(cx, |_, w, _| stale_key_notification(w))
                .expect("deliver key notification");
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

#[cfg(target_os = "macos")]
fn stale_key_notification(window: &gpui::Window) {
    use objc::{
        class, msg_send,
        runtime::{BOOL, NO, Object},
        sel, sel_impl,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).unwrap().as_raw()
    else {
        panic!("expected AppKit");
    };
    // The GPUI window owns the NSView and its window for this main-thread callback.
    unsafe {
        let view = handle.ns_view.as_ptr().cast::<Object>();
        let native: *mut Object = msg_send![view, window];
        assert!(!native.is_null());
        let key: BOOL = msg_send![native, isKeyWindow];
        assert_eq!(key, NO);
        let delegate: *mut Object = msg_send![native, delegate];
        assert!(!delegate.is_null());
        let name: *mut Object = msg_send![class!(NSString), stringWithUTF8String:c"NSWindowDidBecomeKeyNotification".as_ptr()];
        let notification: *mut Object =
            msg_send![class!(NSNotification), notificationWithName:name object:native];
        // Restoration can deliver didBecomeKey after the window has already lost focus.
        // GPUI then calls resignKeyWindow, which can synchronously call back into GPUI.
        let _: () = msg_send![delegate, windowDidBecomeKey:notification];
    }
    println!("PASS macOS reentrant key-window notification");
}
