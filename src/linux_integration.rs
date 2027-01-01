//! Stands in for the installer the first time the `AppImage` runs, since an `AppImage` has no install step: adds Fedra to
//! the applications menu and, if asked, to the desktop and the programs that start with the session.

use std::{
	env,
	ffi::OsStr,
	fs, io,
	os::unix::{ffi::OsStrExt, fs::PermissionsExt},
	path::{Path, PathBuf},
	process::Command,
};

use wxdragon::prelude::Frame;

use crate::{
	AppState, STARTUP_ARG,
	ui::dialogs::{self, SetupChoices},
};

const DESKTOP_FILE: &str = "fedra.desktop";
/// The one the `AppImage` is built with, whose command is swapped for the path to the `AppImage`.
const DESKTOP_ENTRY: &str = include_str!("../fedra.desktop");
const ICON: &[u8] = include_bytes!("../assets/fedra.png");

/// Does nothing unless this is an `AppImage` that hasn't been set up. Canceling leaves it to ask again next time.
pub fn offer_setup(frame: &Frame, state: &mut AppState) {
	let Some(appimage) = env::var_os("APPIMAGE").map(PathBuf::from) else { return };
	if state.config.linux_setup_done {
		return;
	}
	let Some(choices) = dialogs::show_linux_setup_dialog(frame) else { return };
	if let Err(err) = set_up(&appimage, choices) {
		dialogs::show_error(frame, &anyhow::Error::new(err).context("Couldn't finish setting up Fedra"));
		return;
	}
	state.config.linux_setup_done = true;
	if let Err(err) = state.save_config() {
		tracing::warn!(error = format!("{err:#}"), "couldn't save that Fedra is set up");
	}
}

fn set_up(appimage: &Path, choices: SetupChoices) -> io::Result<()> {
	let appimage = appimage.to_str().ok_or_else(|| io::Error::other("the path to the AppImage isn't valid UTF-8"))?;
	let data = base_dir("XDG_DATA_HOME", ".local/share")?;
	let icons = data.join("icons/hicolor/256x256/apps");
	fs::create_dir_all(&icons)?;
	fs::write(icons.join("fedra.png"), ICON)?;
	let applications = data.join("applications");
	fs::create_dir_all(&applications)?;
	let entry = desktop_entry(appimage, "");
	fs::write(applications.join(DESKTOP_FILE), &entry)?;
	run_if_there("update-desktop-database", &[applications.as_os_str()]);
	if choices.run_at_startup {
		let autostart = base_dir("XDG_CONFIG_HOME", ".config")?.join("autostart");
		fs::create_dir_all(&autostart)?;
		fs::write(autostart.join(DESKTOP_FILE), desktop_entry(appimage, STARTUP_ARG))?;
	}
	if choices.desktop_shortcut {
		if let Some(desktop) = desktop_dir()? {
			add_desktop_shortcut(&desktop, &entry)?;
		} else {
			tracing::info!("there's no desktop folder to put a shortcut in");
		}
	}
	Ok(())
}

/// The desktop entry, starting `appimage` with `argument`, if there is one.
fn desktop_entry(appimage: &str, argument: &str) -> String {
	let command = format!("Exec={} {argument}", quote_for_exec(appimage));
	let mut entry = String::new();
	for line in DESKTOP_ENTRY.lines() {
		entry.push_str(if line.starts_with("Exec=") { command.trim_end() } else { line });
		entry.push('\n');
	}
	entry
}

/// Quotes `path` for a desktop entry's `Exec`. Its quoting rules escape with a backslash, and then the rules for any
/// string value escape each backslash again. A percent sign would start a field code.
fn quote_for_exec(path: &str) -> String {
	let mut quoted = String::from("\"");
	for ch in path.chars() {
		match ch {
			'\\' => quoted.push_str(r"\\\\"),
			'"' | '`' | '$' => {
				quoted.push_str(r"\\");
				quoted.push(ch);
			}
			'%' => quoted.push_str("%%"),
			_ => quoted.push(ch),
		}
	}
	quoted.push('"');
	quoted
}

/// File managers only start a desktop entry on the desktop if it's executable, and GNOME's also wants it trusted.
fn add_desktop_shortcut(desktop: &Path, entry: &str) -> io::Result<()> {
	let path = desktop.join(DESKTOP_FILE);
	fs::write(&path, entry)?;
	fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
	run_if_there("gio", &["set".as_ref(), path.as_os_str(), "metadata::trusted".as_ref(), "true".as_ref()]);
	Ok(())
}

/// The desktop folder, which is named in the user's language, or `None` if there isn't one.
fn desktop_dir() -> io::Result<Option<PathBuf>> {
	let home = home_dir()?;
	let named = Command::new("xdg-user-dir")
		.arg("DESKTOP")
		.output()
		.ok()
		.filter(|output| output.status.success())
		.map(|output| PathBuf::from(OsStr::from_bytes(output.stdout.trim_ascii_end())))
		.filter(|dir| !dir.as_os_str().is_empty());
	let dir = named.unwrap_or_else(|| home.join("Desktop"));
	// `xdg-user-dir` answers the home folder when there's no desktop folder.
	Ok(Some(dir).filter(|dir| *dir != home && dir.is_dir()))
}

/// The folder `variable` names, or `fallback` in the home folder. The XDG rules say to ignore a relative one.
fn base_dir(variable: &str, fallback: &str) -> io::Result<PathBuf> {
	match env::var_os(variable).map(PathBuf::from).filter(|dir| dir.is_absolute()) {
		Some(dir) => Ok(dir),
		None => Ok(home_dir()?.join(fallback)),
	}
}

fn home_dir() -> io::Result<PathBuf> {
	env::var_os("HOME").map(PathBuf::from).ok_or_else(|| io::Error::other("HOME isn't set"))
}

/// For the desktop's own tools, which not every desktop has and which only speed things up.
fn run_if_there(program: &str, args: &[&OsStr]) {
	match Command::new(program).args(args).status() {
		Ok(status) if status.success() => {}
		Ok(status) => tracing::debug!(program, %status, "a desktop tool failed"),
		Err(err) => tracing::debug!(program, error = %err, "couldn't run a desktop tool"),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_entry_starts_the_appimage() {
		let entry = desktop_entry("/home/me/My Apps/fedra.AppImage", "");
		assert!(entry.contains("\nExec=\"/home/me/My Apps/fedra.AppImage\"\n"), "{entry}");
		assert!(entry.starts_with("[Desktop Entry]\n"));
		assert!(entry.contains("\nIcon=fedra\n"));
	}

	#[test]
	fn the_autostart_entry_says_it_is_starting_with_the_session() {
		let entry = desktop_entry("/opt/fedra.AppImage", STARTUP_ARG);
		assert!(entry.contains("\nExec=\"/opt/fedra.AppImage\" --startup\n"), "{entry}");
	}

	#[test]
	fn special_characters_in_the_path_are_escaped() {
		assert_eq!(quote_for_exec("/a$b/100%"), r#""/a\\$b/100%%""#);
		assert_eq!(quote_for_exec(r"/a\b"), r#""/a\\\\b""#);
	}
}
