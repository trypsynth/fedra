//! Spell checking is only there on Windows and macOS. Other platforms get these no-ops with the same names, so callers
//! need no `cfg`.

use wxdragon::prelude::*;

/// Whether this platform has a spell checker to offer the options dialog.
pub const AVAILABLE: bool = false;
/// What the language choice calls the spell checker's own pick.
pub const DEFAULT_LANGUAGE_NAME: &str = "System default";
/// How to get at the mistakes, as the options dialog says it.
pub const HOW_TO_FIX: &str = "";

pub const fn languages() -> Vec<(String, String)> {
	Vec::new()
}

pub const fn configure(_enabled: bool, _language: &str) {}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "the same signature as the macOS version")]
pub const fn install(_field: &TextCtrl) {}
