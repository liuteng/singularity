// AppKit invokes this target on the main thread. Defer GPUI work to its event loop.
#![allow(unexpected_cfgs)]
use cocoa_foundation::foundation::NSSize;
use objc::{
    class,
    declare::ClassDecl,
    msg_send,
    runtime::{Object, Sel, YES},
    sel, sel_impl,
};
use std::sync::atomic::{AtomicBool, Ordering};
pub static OPEN: AtomicBool = AtomicBool::new(false);
extern "C" fn show(_: &Object, _: Sel, _: *mut Object) {
    OPEN.store(true, Ordering::Release);
}
pub fn install() {
    // One status item and retained target for the application lifetime.
    unsafe {
        let mut decl = ClassDecl::new("SingularityStatusTarget", class!(NSObject)).unwrap();
        decl.add_method(
            sel!(showSingularity:),
            show as extern "C" fn(&Object, Sel, *mut Object),
        );
        let target: *mut Object = msg_send![decl.register(), new];
        let bar: *mut Object = msg_send![class!(NSStatusBar), systemStatusBar];
        let item: *mut Object = msg_send![bar,statusItemWithLength:-1.0f64];
        let _: *mut Object = msg_send![item, retain];
        let button: *mut Object = msg_send![item, button];
        let logo = include_bytes!("../assets/Tray.png");
        let data: *mut Object =
            msg_send![class!(NSData), dataWithBytes:logo.as_ptr() length:logo.len()];
        let image: *mut Object = msg_send![class!(NSImage), alloc];
        let image: *mut Object = msg_send![image, initWithData:data];
        let label: *mut Object =
            msg_send![class!(NSString), stringWithUTF8String:c"Singularity".as_ptr()];
        if image.is_null() {
            let _: () = msg_send![button, setTitle:label];
        } else {
            let _: () = msg_send![image, setSize:NSSize::new(20., 20.)];
            let _: () = msg_send![image, setTemplate:YES];
            let _: () = msg_send![button, setImage:image];
            let _: () = msg_send![image, release];
        }
        let _: () = msg_send![button, setToolTip:label];
        let _: () = msg_send![button, setAccessibilityLabel:label];
        let _: () = msg_send![button,setTarget:target];
        let _: () = msg_send![button,setAction:sel!(showSingularity:)];
    }
}
