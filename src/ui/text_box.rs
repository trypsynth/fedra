//! The text boxes that posts are written in: ordinary ones, where the platform's own can check spelling or nothing does.
//! Windows uses wordsmith's box instead, and this has the same methods.

use std::ops::Range;

use wordsmith::completion::Field;
use wxdragon::prelude::*;

use super::{keys, spell_check};

/// A text box that checks spelling, where the platform has a spell checker.
#[derive(Clone, Copy)]
pub struct TextBox(TextCtrl);

#[allow(clippy::trivially_copy_pass_by_ref, reason = "the same signatures as the Windows version")]
impl TextBox {
	/// Creates an empty box for any number of lines. The label before it names it here.
	pub fn new(parent: &Panel, _label: &str) -> Self {
		Self::create(TextCtrl::builder(parent).with_style(TextCtrlStyle::MultiLine).build())
	}

	/// Creates an empty box for one line.
	pub fn single_line(parent: &Panel, _label: &str) -> Self {
		Self::create(TextCtrl::builder(parent).build())
	}

	#[allow(clippy::missing_const_for_fn, reason = "installing the spell checker on macOS isn't const")]
	fn create(control: TextCtrl) -> Self {
		spell_check::install(&control);
		Self(control)
	}

	/// What to add to a sizer, show, and enable. On Windows that's a panel around the box.
	pub const fn panel(&self) -> TextCtrl {
		self.0
	}

	pub fn value(&self) -> String {
		self.0.get_value()
	}

	pub fn set_value(&self, value: &str) {
		self.0.set_value(value);
	}

	/// Sets the text without calling what [`Self::on_text_changed`] set.
	pub fn change_value(&self, value: &str) {
		self.0.change_value(value);
	}

	pub fn set_caret_to_end(&self) {
		self.0.set_insertion_point_end();
	}

	pub fn set_focus(&self) {
		WxWidget::set_focus(&self.0);
	}

	pub fn on_text_changed(&self, changed: impl Fn() + 'static) {
		self.0.on_text_changed(move |_| changed());
	}

	/// Calls `enter` when Enter is pressed here without modifiers. If it returns true, the key does nothing else.
	pub fn on_enter(&self, enter: impl Fn() -> bool + 'static) {
		self.0.on_key_down(move |event| {
			let used = matches!(&event, WindowEventData::Keyboard(key)
				if key.get_key_code() == Some(keys::RETURN)
					&& !key.shift_down() && !key.control_down() && !key.alt_down()
					&& enter());
			event.skip(!used);
		});
	}
}

impl Field for TextBox {
	fn text(&self) -> String {
		self.value()
	}

	fn caret(&self) -> usize {
		Field::caret(&self.0)
	}

	fn replace(&self, range: Range<usize>, with: &str) {
		Field::replace(&self.0, range, with);
	}

	fn has_focus(&self) -> bool {
		Field::has_focus(&self.0)
	}

	fn set_focus(&self) {
		Self::set_focus(self);
	}
}
