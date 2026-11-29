//! Moving the screen reader to the control a dialog opens on. On macOS it reads a new window from its first element,
//! the label before the control, unless the window names the control it opens on.

use objc2::{class, msg_send, runtime::AnyObject};
use wxdragon::prelude::*;

/// Makes `control` the one its window opens on, so the screen reader starts there. Call it before the window is shown.
pub fn open_on(control: &impl WxWidget) {
	let view = focusable_view(control.get_handle().cast::<AnyObject>());
	if view.is_null() {
		return;
	}
	unsafe {
		let window: *mut AnyObject = msg_send![view, window];
		if !window.is_null() {
			let _: () = msg_send![window, setInitialFirstResponder: view];
		}
	}
}

/// The view that takes focus for `view`: the text view inside a multi-line text box's scroll view, or `view` itself.
fn focusable_view(view: *mut AnyObject) -> *mut AnyObject {
	if view.is_null() {
		return view;
	}
	unsafe {
		let is_scroll_view: bool = msg_send![view, isKindOfClass: class!(NSScrollView)];
		if is_scroll_view { msg_send![view, documentView] } else { view }
	}
}
