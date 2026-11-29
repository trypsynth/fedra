//! Spell checking for the text boxes of Fedra's dialogs, using macOS' own spell checker.
//!
//! The text views underline mistakes and offer fixes on their context menu themselves, and the screen reader reads a
//! mistake as misspelled. Command+Semicolon selects the next one, as it does in other Mac apps.

use std::{cell::RefCell, ptr};

use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSRange, NSString};
use wxdragon::prelude::*;

/// Whether this platform has a spell checker to offer the options dialog.
pub const AVAILABLE: bool = true;
/// The screen reader says a word is misspelled itself, as its verbosity settings ask, so there's no option for it.
pub const CAN_ANNOUNCE: bool = false;
/// What the language choice calls the spell checker's own pick.
pub const DEFAULT_LANGUAGE_NAME: &str = "Automatic by language";
/// The key that goes to the next mistake, as the options dialog names it.
pub const NEXT_MISTAKE_KEY: &str = "Command+Semicolon";

thread_local! {
	static ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
	/// The boxes being checked, so a change to the setting reaches the open ones.
	static FIELDS: RefCell<Vec<TextCtrl>> = const { RefCell::new(Vec::new()) };
}

fn spell_checker() -> *mut AnyObject {
	unsafe { msg_send![class!(NSSpellChecker), sharedSpellChecker] }
}

fn ns_string(text: &str) -> Retained<NSString> {
	NSString::from_str(text)
}

/// The tags and names of the languages the spell checker has, sorted by name.
pub fn languages() -> Vec<(String, String)> {
	unsafe {
		let tags: *mut AnyObject = msg_send![spell_checker(), availableLanguages];
		let locale: *mut AnyObject = msg_send![class!(NSLocale), currentLocale];
		let count: usize = msg_send![tags, count];
		let mut out: Vec<(String, String)> = (0..count)
			.map(|index| {
				let tag: *mut NSString = msg_send![tags, objectAtIndex: index];
				let tag = (*tag).to_string();
				let name: *mut NSString = msg_send![locale, localizedStringForLocaleIdentifier: &*ns_string(&tag)];
				let name = if name.is_null() { tag.clone() } else { (*name).to_string() };
				(tag, name)
			})
			.collect();
		out.sort_by(|a, b| a.1.cmp(&b.1));
		out
	}
}

/// `language` is a tag from [`languages`], or empty for the spell checker to tell the language from the text.
pub fn configure(enabled: bool, _announce: bool, language: &str) {
	ENABLED.set(enabled);
	unsafe {
		let checker = spell_checker();
		// A tag saved on Windows is written en-US, and macOS writes it en_US.
		let language = language.replace('-', "_");
		let chosen = !language.is_empty() && {
			let set: bool = msg_send![checker, setLanguage: &*ns_string(&language)];
			set
		};
		let _: () = msg_send![checker, setAutomaticallyIdentifiesLanguages: !chosen];
	}
	FIELDS.with_borrow(|fields| fields.iter().for_each(apply));
}

/// A hidden label, kept so callers match the Windows build. Messages go through [`crate::speech`] here.
pub fn announcer(parent: &impl WxWidget) -> StaticText {
	let label = StaticText::builder(parent).with_label("").with_size(Size::new(0, 0)).build();
	label.show(false);
	label
}

/// The text view that edits `field`: its own for a multi-line box, or the window's shared one while a single-line
/// box is being edited.
fn text_view(field: &TextCtrl) -> Option<*mut AnyObject> {
	let view = field.get_handle().cast::<AnyObject>();
	if view.is_null() {
		return None;
	}
	unsafe {
		let is_scroll_view: bool = msg_send![view, isKindOfClass: class!(NSScrollView)];
		let is_text_field: bool = msg_send![view, isKindOfClass: class!(NSTextField)];
		let editor: *mut AnyObject = if is_scroll_view {
			msg_send![view, documentView]
		} else if is_text_field {
			msg_send![view, currentEditor]
		} else {
			view
		};
		let is_text_view: bool = !editor.is_null() && msg_send![editor, isKindOfClass: class!(NSTextView)];
		is_text_view.then_some(editor)
	}
}

fn apply(field: &TextCtrl) {
	if let Some(view) = text_view(field) {
		set_checking(view, ENABLED.get());
	}
}

fn set_checking(view: *mut AnyObject, on: bool) {
	unsafe {
		let _: () = msg_send![view, setContinuousSpellCheckingEnabled: on];
	}
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "the same signature as the Windows version")]
pub const fn text_changed(_field: &TextCtrl) {}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "the same signature as the Windows version")]
pub const fn refresh(_field: &TextCtrl) {}

pub fn install(field: &TextCtrl, _announcer: StaticText) {
	FIELDS.with_borrow_mut(|fields| fields.push(*field));
	apply(field);
	let target = *field;
	field.bind_internal(EventType::KEY_DOWN, move |event| {
		let event = WindowEventData::new(event);
		if let WindowEventData::Keyboard(key) = &event
			&& key.get_key_code() == Some(i32::from(b';'))
			&& key.control_down()
			&& !key.alt_down()
			&& !key.shift_down()
		{
			event.skip(false);
			next_error(&target);
			return;
		}
		event.skip(true);
	});
	// A single-line box is edited by a text view the whole window shares, made when the box gets focus. Checking is
	// turned on for this box only, and off again as it leaves, so the window's other boxes aren't checked.
	let focused = *field;
	field.bind_internal(EventType::SET_FOCUS, move |event| {
		apply(&focused);
		event.skip(true);
	});
	let blurred = *field;
	field.bind_internal(EventType::KILL_FOCUS, move |event| {
		if !blurred.is_multiline()
			&& let Some(view) = text_view(&blurred)
		{
			set_checking(view, false);
		}
		event.skip(true);
	});
}

/// Stops checking `field`, so nothing reaches it once its dialog is closing.
pub fn detach(field: &TextCtrl) {
	let handle = field.handle_ptr();
	FIELDS.with_borrow_mut(|fields| fields.retain(|watched| watched.handle_ptr() != handle));
}

/// Selects the next misspelled word after the caret in `field`, wrapping to the first, for the screen reader to read.
/// Its fixes are on the box's own context menu. Says so when there's nothing to select or spell checking is off.
pub fn next_error(field: &TextCtrl) {
	if !ENABLED.get() {
		crate::speech::speak("Spell checking is off. Turn it on in Settings, on the Composing tab.");
		return;
	}
	if !field.has_focus() {
		field.set_focus();
	}
	let Some(view) = text_view(field) else { return };
	let mistake = unsafe {
		let text: *mut NSString = msg_send![view, string];
		let selected: NSRange = msg_send![view, selectedRange];
		let tag: isize = msg_send![view, spellCheckerDocumentTag];
		let start = isize::try_from(selected.end()).unwrap_or(0);
		let found: NSRange = msg_send![
			spell_checker(),
			checkSpellingOfString: text,
			startingAt: start,
			language: ptr::null_mut::<AnyObject>(),
			wrap: true,
			inSpellDocumentWithTag: tag,
			wordCount: ptr::null_mut::<isize>()
		];
		(found.length > 0).then_some(found)
	};
	let Some(range) = mistake else {
		crate::speech::speak("No spelling errors");
		return;
	};
	unsafe {
		let _: () = msg_send![view, setSelectedRange: range];
		let _: () = msg_send![view, scrollRangeToVisible: range];
	}
}
