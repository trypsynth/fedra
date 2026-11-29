//! Speech through the screen reader's own announcements. Without global shortcuts there's no
//! speaking from the background, so this only ever talks to the screen reader Fedra is in front of.

use std::cell::{Cell, OnceCell, RefCell};

use live_region::Priority;
use wxdragon::prelude::*;

thread_local! {
	static LABEL: Cell<Option<StaticText>> = const { Cell::new(None) };
	static DELAY: OnceCell<Timer<Frame>> = const { OnceCell::new() };
	static DELAYED_TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Makes the hidden label announcements go through.
pub fn init(frame: &Frame) {
	let label = StaticText::builder(frame).with_label("").build();
	label.show(false);
	LABEL.set(Some(label));
	let timer = Timer::new(frame);
	timer.on_tick(|_| speak_queued(&DELAYED_TEXT.take()));
	DELAY.with(|delay| delay.set(timer).ok());
}

pub fn speak(text: &str) {
	announce(text, Priority::High);
}

pub fn speak_queued(text: &str) {
	announce(text, Priority::Medium);
}

fn announce(text: &str, priority: Priority) {
	if let Some(label) = LABEL.get() {
		live_region::announce_with_priority(label, text, priority);
	}
}

/// Says `text` after `milliseconds`, queued behind whatever is being said then. A later call replaces one still waiting.
#[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "only macOS has to wait for the screen reader"))]
pub fn speak_queued_after(text: &str, milliseconds: i32) {
	DELAYED_TEXT.set(text.to_string());
	DELAY.with(|delay| delay.get().map(|timer| timer.start(milliseconds, true)));
}
