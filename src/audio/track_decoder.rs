//! Decodes the audio track of a media file, ignoring any other tracks.
//!
//! rodio's own decoder (as of 0.23) handles files with one track fine, but
//! not videos: it picks the audio track, then feeds every packet in the file
//! to the audio decoder, video included, which ends playback after a fraction
//! of a second. It also takes the length from the video track while reading
//! it in the audio track's units, so the total time came out wrong and seeking
//! was capped well short of the end. Video attachments are almost always a
//! video track followed by an audio track, so this decoder stays on the audio
//! track for every packet, length and seek.

use std::{fs::File, num::NonZero, sync::Arc, time::Duration};

use rodio::{ChannelCount, Sample, SampleRate, Source, source::SeekError};
use symphonia::core::{
	audio::{SampleBuffer, SignalSpec},
	codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions},
	errors::Error,
	formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
	io::{MediaSourceStream, MediaSourceStreamOptions},
	meta::MetadataOptions,
	probe::Hint,
	units::{Time, TimeBase},
};

/// Why a file couldn't be opened for playback.
#[derive(Debug)]
pub enum OpenError {
	/// The file is fine, it just has no sound in it (e.g. a GIF-style video).
	NoAudio,
	/// The file isn't in a format or codec that can be decoded.
	Unsupported(Error),
}

impl std::fmt::Display for OpenError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::NoAudio => f.write_str("it has no sound"),
			Self::Unsupported(e) => write!(f, "{e}"),
		}
	}
}

pub struct TrackDecoder {
	format: Box<dyn FormatReader>,
	decoder: Box<dyn Decoder>,
	track_id: u32,
	time_base: Option<TimeBase>,
	total_duration: Option<Duration>,
	spec: SignalSpec,
	buffer: Vec<Sample>,
	offset: usize,
}

impl TrackDecoder {
	pub fn open(file: File) -> Result<Self, OpenError> {
		let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
		let probed = symphonia::default::get_probe()
			.format(
				&Hint::new(),
				stream,
				&FormatOptions { enable_gapless: true, ..FormatOptions::default() },
				&MetadataOptions::default(),
			)
			.map_err(OpenError::Unsupported)?;
		let format = probed.format;
		// Video tracks show up with a null codec (symphonia only knows audio
		// codecs), and audio ones always carry a sample rate.
		let track = format
			.tracks()
			.iter()
			.find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
			.ok_or(OpenError::NoAudio)?;
		let params = &track.codec_params;
		let decoder = symphonia::default::get_codecs()
			.make(params, &DecoderOptions::default())
			.map_err(OpenError::Unsupported)?;
		let time_base = params.time_base;
		let total_duration = time_base
			.zip(params.n_frames)
			.map(|(base, frames)| time_to_duration(base.calc_time(frames)))
			.filter(|d| !d.is_zero());
		let spec = SignalSpec::new(params.sample_rate.unwrap_or(44_100), params.channels.unwrap_or_default());
		let mut this = Self {
			track_id: track.id,
			format,
			decoder,
			time_base,
			total_duration,
			spec,
			buffer: Vec::new(),
			offset: 0,
		};
		// Decode the first packet up front so the real channel count and
		// sample rate are known before anything asks (AAC in particular often
		// doesn't say until it's decoded), and so a file that can't actually be
		// decoded fails here instead of playing silence.
		match this.decode_next() {
			Ok(true) => Ok(this),
			Ok(false) => Err(OpenError::NoAudio),
			Err(e) => Err(OpenError::Unsupported(e)),
		}
	}

	/// Decodes the next packet of the audio track into the buffer. `Ok(false)`
	/// means the track has ended.
	fn decode_next(&mut self) -> Result<bool, Error> {
		loop {
			let packet = match self.format.next_packet() {
				Ok(packet) => packet,
				Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
				// A chained Ogg stream changing its parameters; not worth
				// handling for an attachment.
				Err(Error::ResetRequired) => return Ok(false),
				Err(e) => return Err(e),
			};
			if packet.track_id() != self.track_id {
				continue;
			}
			let decoded = match self.decoder.decode(&packet) {
				Ok(decoded) => decoded,
				// A corrupt packet: skip it rather than stopping playback.
				Err(Error::DecodeError(_)) => continue,
				Err(e) => return Err(e),
			};
			if decoded.frames() == 0 || decoded.spec().channels.count() == 0 {
				continue;
			}
			self.spec = *decoded.spec();
			let mut samples = SampleBuffer::<Sample>::new(decoded.capacity() as u64, self.spec);
			samples.copy_interleaved_ref(decoded);
			self.buffer.clear();
			self.buffer.extend_from_slice(samples.samples());
			self.offset = 0;
			return Ok(true);
		}
	}

	fn channel_count(&self) -> usize {
		self.spec.channels.count().max(1)
	}
}

fn time_to_duration(time: Time) -> Duration {
	Duration::from_secs(time.seconds) + Duration::from_secs_f64(time.frac.clamp(0.0, 0.999_999_999))
}

impl Iterator for TrackDecoder {
	type Item = Sample;

	fn next(&mut self) -> Option<Sample> {
		if self.offset >= self.buffer.len() && !self.decode_next().unwrap_or(false) {
			return None;
		}
		let sample = *self.buffer.get(self.offset)?;
		self.offset += 1;
		Some(sample)
	}
}

impl Source for TrackDecoder {
	fn current_span_len(&self) -> Option<usize> {
		Some(self.buffer.len().saturating_sub(self.offset))
	}

	fn channels(&self) -> ChannelCount {
		NonZero::new(u16::try_from(self.channel_count()).unwrap_or(u16::MAX)).unwrap_or(NonZero::<u16>::MIN)
	}

	fn sample_rate(&self) -> SampleRate {
		NonZero::new(self.spec.rate).unwrap_or(NonZero::<u32>::MIN)
	}

	fn total_duration(&self) -> Option<Duration> {
		self.total_duration
	}

	fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
		let target = self.total_duration.map_or(pos, |total| pos.min(total));
		// Keep the same channel lined up after the seek, or left and right
		// would swap.
		let channel = self.offset % self.channel_count();
		let seeked = self
			.format
			.seek(SeekMode::Accurate, SeekTo::Time { time: target.as_secs_f64().into(), track_id: Some(self.track_id) })
			.map_err(|e| SeekError::Other(Arc::new(e)))?;
		self.decoder.reset();
		self.buffer.clear();
		self.offset = 0;
		// Seeking lands on the packet before the target; skip forward to it.
		if let Some(base) = self.time_base {
			let skip = time_to_duration(base.calc_time(seeked.required_ts.saturating_sub(seeked.actual_ts)));
			#[allow(
				clippy::cast_possible_truncation,
				clippy::cast_sign_loss,
				clippy::cast_precision_loss,
				reason = "a sample count well within range"
			)]
			let frames = (skip.as_secs_f64() * f64::from(self.spec.rate)).round() as usize;
			for _ in 0..frames * self.channel_count() {
				self.next();
			}
		}
		for _ in 0..channel {
			self.next();
		}
		Ok(())
	}
}
