#[cfg(not(windows))]
mod portable;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
pub use portable::speak_queued_after;
#[cfg(not(windows))]
pub use portable::{init, speak, speak_queued};
#[cfg(windows)]
pub use windows::{fedra_in_foreground, init, speak, speak_queued};
