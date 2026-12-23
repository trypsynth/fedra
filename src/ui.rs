pub mod app_shell;
pub mod commands;
pub mod dialogs;
pub mod ids;
pub mod keys;
#[cfg(target_os = "macos")]
pub mod mac_focus;
#[cfg(target_os = "macos")]
mod mac_shortcuts;
pub mod menu;
mod shortcuts;
#[cfg(windows)]
pub mod spell_check;
#[cfg(target_os = "macos")]
#[path = "ui/spell_check_mac.rs"]
pub mod spell_check;
#[cfg(not(any(windows, target_os = "macos")))]
#[path = "ui/spell_check_stub.rs"]
pub mod spell_check;
#[cfg(not(windows))]
pub mod text_box;
#[cfg(windows)]
pub use wordsmith::spelling as text_box;
pub mod timeline_list;
pub mod timeline_view;
pub mod update_check;
pub mod window;
