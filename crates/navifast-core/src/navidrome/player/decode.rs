//! Decode to bounded stereo PCM blocks. Output DSP belongs to the continuous source.

use symphonia::core::{
    audio::{SampleBuffer, SignalSpec},
    codecs::DecoderOptions,
    errors::Error,
    formats::{FormatOptions, SeekMode, SeekTo},
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    probe::Hint,
    units::Time,
};

use super::{PCM_BLOCK_SAMPLES, RATE};

#[cfg(test)]
pub(super) fn decode_raw(
    source: Box<dyn MediaSource>,
    suffix: &str,
    position: f64,
    consume: impl FnMut(Vec<f32>) -> bool,
) -> Result<(), String> {
    decode_observed(source, suffix, position, None, |_| {}, consume)
}

#[cfg(test)]
pub(super) fn decode_mp3(
    source: Box<dyn MediaSource>,
    position: f64,
    consume: impl FnMut(Vec<f32>) -> bool,
) -> Result<(), String> {
    decode_observed(
        source,
        "mp3",
        position,
        Some(symphonia::core::codecs::CODEC_TYPE_MP3),
        |_| {},
        consume,
    )
}

pub(super) fn decode_observed(
    source: Box<dyn MediaSource>,
    suffix: &str,
    position: f64,
    expected: Option<symphonia::core::codecs::CodecType>,
    mut observe: impl FnMut(super::super::audio::Decoded),
    mut consume: impl FnMut(Vec<f32>) -> bool,
) -> Result<(), String> {
    let mut hint = Hint::new();
    if !suffix.is_empty() {
        hint.with_extension(suffix);
    }
    let stream = MediaSourceStream::new(source, Default::default());
    let mut format = symphonia::default::get_probe().format(&hint, stream, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default())
        .map_err(|_| "This audio format could not be opened. Supported originals include MP3, FLAC, WAV, AAC/ALAC, AIFF and Vorbis.".to_owned())?.format;
    let track = format.default_track().ok_or("No audio track was found.")?;
    if expected.is_some_and(|codec| codec != track.codec_params.codec) {
        return Err("The server returned a different codec instead of MP3. Check its MP3 encoder or choose another quality.".into());
    }
    let codec = symphonia::default::get_codecs()
        .get_codec(track.codec_params.codec)
        .map(|c| c.short_name.to_owned())
        .unwrap_or_default();
    let bit_depth = track.codec_params.bits_per_sample.filter(|v| *v > 0);
    let mut observed = None;
    let track_id = track.id;
    let time_base = track.codec_params.time_base;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| "This audio codec is not supported for original-file playback.".to_owned())?;
    if position > 0.0 {
        if time_base.is_none() {
            return Err("This file does not provide timestamps needed for seeking.".into());
        }
        format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::from(position),
                    track_id: Some(track_id),
                },
            )
            .map_err(|_| {
                "The decoder could not seek in this file. Press Play to retry.".to_owned()
            })?;
        decoder.reset();
    }
    let mut resampler = None;
    let mut source_rate = 0;
    let mut sample_buf: Option<(u64, SignalSpec, SampleBuffer<f32>)> = None;
    let mut mono_scratch: Vec<f32> = Vec::new();
    let mut resampled_scratch: Vec<f32> = Vec::new();
    let mut pending = Vec::with_capacity(PCM_BLOCK_SAMPLES);
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(Error::IoError(error)) => return Err(error.to_string()),
            Err(_) => return Err("The audio file could not be read.".into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = decoder
            .decode(&packet)
            .map_err(|_| "The audio file contains unsupported or damaged data.".to_owned())?;
        let spec = *decoded.spec();
        let channels = spec.channels.count();
        if channels == 0 || channels > 2 {
            return Err("Only mono and stereo audio are supported. Multichannel conversion is not available yet.".into());
        }
        if observed != Some((spec.rate, channels)) {
            observe(super::super::audio::Decoded {
                codec: codec.clone(),
                sample_rate: spec.rate,
                channels: channels as u32,
                bit_depth,
            });
            observed = Some((spec.rate, channels));
        }
        if source_rate != spec.rate {
            source_rate = spec.rate;
            resampler = crate::resample::Resampler::new(spec.rate, RATE, 2);
        }
        let capacity = decoded.capacity() as u64;
        let buffer = match &mut sample_buf {
            Some((cap, cached_spec, buf)) if *cap >= capacity && *cached_spec == spec => buf,
            slot => {
                *slot = Some((capacity, spec, SampleBuffer::<f32>::new(capacity, spec)));
                &mut slot.as_mut().unwrap().2
            }
        };
        buffer.copy_interleaved_ref(decoded);
        let start = time_base
            .map(|base| base.calc_time(packet.ts()))
            .map(|t| t.seconds as f64 + t.frac)
            .unwrap_or(0.0);
        let skip = if position > start {
            ((position - start) * f64::from(spec.rate)).round() as usize
        } else {
            0
        };
        let raw_samples = buffer.samples();
        let stereo_slice: &[f32] = if channels == 2 {
            let offset = skip.saturating_mul(2).min(raw_samples.len());
            let trimmed = &raw_samples[offset..];
            &trimmed[..trimmed.len() - (trimmed.len() & 1)]
        } else {
            mono_scratch.clear();
            let offset = skip.min(raw_samples.len());
            mono_scratch.reserve((raw_samples.len() - offset) * 2);
            for &sample in &raw_samples[offset..] {
                mono_scratch.push(sample);
                mono_scratch.push(sample);
            }
            &mono_scratch
        };
        let pcm: &[f32] = if let Some(resampler) = &mut resampler {
            resampler.process_into(stereo_slice, &mut resampled_scratch);
            &resampled_scratch
        } else {
            stereo_slice
        };
        let mut rest = pcm;
        while !rest.is_empty() {
            let need = PCM_BLOCK_SAMPLES - pending.len();
            let take = need.min(rest.len());
            pending.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if pending.len() == PCM_BLOCK_SAMPLES {
                let block = std::mem::replace(&mut pending, Vec::with_capacity(PCM_BLOCK_SAMPLES));
                if !consume(block) {
                    return Ok(());
                }
            }
        }
    }
    if !pending.is_empty() {
        let _ = consume(pending);
    }
    Ok(())
}
