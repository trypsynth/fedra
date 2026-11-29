//! Spell checking is only built on Windows, where it uses the system spell checker.
//! Other platforms get these no-ops with the same names, so callers need no `cfg`.

use wxdragon::prelude::*;

/// Whether this platform has a spell checker to offer the options dialog.
pub const AVAILABLE: bool = false;
/// Whether Fedra says when a word is misspelled itself, as an option.
pub const CAN_ANNOUNCE: bool = false;
/// What the language choice calls the spell checker's own pick.
pub const DEFAULT_LANGUAGE_NAME: &str = "System default";
/// The key that goes to the next mistake, as the options dialog names it.
pub const NEXT_MISTAKE_KEY: &str = "F7";

pub fn languages() -> Vec<(String, String)> {
	Vec::new()
}

pub fn configure(_enabled: bool, _announce: bool, _language: &str) {}

pub fn announce_enabled() -> bool {
	false
}

/// A hidden label, kept so callers match the Windows build. Nothing is ever said through it here.
pub fn announcer(parent: &impl WxWidget) -> StaticText {
	let label = StaticText::builder(parent).with_label("").with_size(Size::new(0, 0)).build();
	label.show(false);
	label
}

pub fn text_changed(_field: &TextCtrl) {}

pub fn refresh(_field: &TextCtrl) {}

pub fn install(_field: &TextCtrl, _announcer: StaticText) {}

pub fn detach(_field: &TextCtrl) {}

pub fn next_error(_field: &TextCtrl) {}
