//! The settings for spell checking, which wordsmith's text boxes do on Windows with the system's own spell checker.
//!
//! The screen reader says a word is misspelled as it reads it, and Shift+F10 on one offers fixes.

use wordsmith::spelling::{self, Settings};

/// Whether this platform has a spell checker to offer the options dialog.
pub const AVAILABLE: bool = true;
/// What the language choice calls the spell checker's own pick.
pub const DEFAULT_LANGUAGE_NAME: &str = "Windows default";
/// How to get at the fixes for a mistake, as the options dialog says it.
pub const HOW_TO_FIX: &str = "Shift+F10 on a mistake offers fixes";

/// The tags and names of the languages the spell checker has, sorted by name.
pub fn languages() -> Vec<(String, String)> {
	spelling::languages()
}

/// Applies the settings. Called at startup and whenever the options change.
pub fn configure(enabled: bool, language: &str) {
	spelling::configure(Settings { enabled, language: language.to_string(), ..Settings::default() });
}
