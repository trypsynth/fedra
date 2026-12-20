//! Shared audio playback helpers built on rodio.
//!
//! Fedra used to hand media playback off to the Windows Media Player Legacy
//! component through wxWidgets' `MediaCtrl`. That component isn't installed on
//! every system and only speaks video-player idioms that don't matter to a
//! screen-reader-first client, so all playback (the favorite/notification
//! sound and attachment playback) goes through rodio instead.

use std::{
	fs::File,
	io::{Cursor, Read, Seek},
	path::Path,
	time::Duration,
};

mod track_decoder;

pub use track_decoder::{OpenError, TrackDecoder};

/// An open handle to the default audio output device.
///
/// Dropping this stops every sound still playing through it, so it must be
/// kept alive for as long as playback should continue.
pub struct AudioOutput {
	sink: rodio::MixerDeviceSink,
}

impl AudioOutput {
	/// Opens the system's default audio output device.
	pub fn open() -> Result<Self, rodio::DeviceSinkError> {
		let mut sink = open_default_with_fitting_buffer()
			.inspect_err(|e| tracing::debug!(error = %e, "couldn't open audio output with a fitted buffer"))
			.or_else(|_| rodio::DeviceSinkBuilder::open_default_sink())?;
		// Closing the media player window or quitting the app drops this
		// handle intentionally; that isn't a failure worth logging.
		sink.log_on_drop(false);
		Ok(Self { sink })
	}

	pub fn mixer(&self) -> &rodio::mixer::Mixer {
		self.sink.mixer()
	}
}

/// About 50ms of audio, which is what rodio aims for on its own.
const TARGET_BUFFER: Duration = Duration::from_millis(50);

/// Opens the default output device with a buffer size it actually supports.
///
/// rodio 0.23's `open_default_sink` always asks for a fixed buffer of about
/// 50ms (2048 frames at 48kHz) without checking the device's supported range.
/// Plenty of macOS devices only accept a much smaller one (e.g. 15..=960
/// frames), so opening failed outright with "Buffer size 2048 is not in the
/// supported range", and rodio's own fallback skips every Core Audio device.
/// That made every attachment fail to play, and every sound stay silent, on
/// those Macs.
fn open_default_with_fitting_buffer() -> Result<rodio::MixerDeviceSink, rodio::DeviceSinkError> {
	use rodio::cpal::traits::{DeviceTrait, HostTrait};
	let device = rodio::cpal::default_host().default_output_device().ok_or(rodio::DeviceSinkError::NoDevice)?;
	let supported = device.default_output_config().map_err(rodio::DeviceSinkError::DefaultSinkConfigError)?;
	let buffer_size = fitting_buffer_size(supported.sample_rate(), supported.buffer_size());
	rodio::DeviceSinkBuilder::from_device(device)?.with_buffer_size(buffer_size).open_stream()
}

/// The fixed buffer size closest to [`TARGET_BUFFER`] that fits `supported`,
/// or the device's own default when it doesn't say what it supports.
fn fitting_buffer_size(sample_rate: u32, supported: &rodio::cpal::SupportedBufferSize) -> rodio::cpal::BufferSize {
	use rodio::cpal::{BufferSize, SupportedBufferSize};
	let target = u32::try_from(u128::from(sample_rate) * TARGET_BUFFER.as_millis() / 1000).unwrap_or(u32::MAX);
	match supported {
		SupportedBufferSize::Range { min, max } if min <= max => BufferSize::Fixed(target.clamp(*min, *max)),
		_ => BufferSize::Default,
	}
}

/// Decodes and plays the audio file at `path` once, independently of any
/// other playback already in progress on `output`. Silently does nothing if
/// the file can't be read or decoded, since this is used for the best-effort
/// favorite/notification sound.
pub fn play_once(output: &AudioOutput, path: &Path) {
	let Ok(file) = File::open(path) else { return };
	let Ok(source) = rodio::Decoder::try_from(file) else { return };
	play_source(output, source);
}

/// Like [`play_once`], for a sound built into the executable.
pub fn play_bytes_once(output: &AudioOutput, bytes: &'static [u8]) {
	let Ok(source) = rodio::Decoder::new(Cursor::new(bytes)) else { return };
	play_source(output, source);
}

fn play_source<R: Read + Seek + Send + Sync + 'static>(output: &AudioOutput, source: rodio::Decoder<R>) {
	let player = rodio::Player::connect_new(output.mixer());
	player.append(source);
	player.detach();
}
