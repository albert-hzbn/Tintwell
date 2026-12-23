//! Decodes the sound of a video.

use symphonia::core::{
    codecs::audio::{
        AudioCodecParameters, AudioDecoder, AudioDecoderOptions,
        well_known::{CODEC_ID_AAC, CODEC_ID_FLAC, CODEC_ID_MP3, CODEC_ID_VORBIS},
    },
    packet::Packet as Coded,
    units::{Duration, Timestamp},
};

use crate::container::{Codec, Result, Track};

enum Decoder {
    Opus(Box<rusty_opus::OpusDecoder>),
    Other(Box<dyn AudioDecoder>),
}

pub struct Sound {
    pub track: Track,
    decoder: Decoder,
    /// Samples per second.
    pub rate: u32,
}

/// Some sound for two channels, left and right in turn, and when it starts.
pub struct Piece {
    pub at: f64,
    pub samples: Vec<f32>,
}

impl Sound {
    pub fn new(track: Track) -> Result<Sound> {
        let (decoder, rate) = decoder(&track)?;
        Ok(Sound { track, decoder, rate })
    }

    pub fn seek(&mut self, seconds: f64) {
        self.track.seek(seconds, false);
        if let Ok((decoder, _)) = decoder(&self.track) {
            self.decoder = decoder;
        }
    }

    pub fn next(&mut self) -> Option<Piece> {
        loop {
            let packet = self.track.next()?;
            let at = packet.at;
            // Damaged packets are left out.
            let samples = match &mut self.decoder {
                Decoder::Opus(decoder) => {
                    const LONGEST: usize = 5760;
                    let mut samples = vec![0.; LONGEST * 2];
                    let Ok(count) = decoder.decode(&packet.data, LONGEST, &mut samples) else { continue };
                    samples.truncate(count * 2);
                    samples
                }
                Decoder::Other(decoder) => {
                    let coded = Coded::new(0, Timestamp::new(0), Duration::new(0), packet.data);
                    let Ok(decoded) = decoder.decode(&coded) else { continue };
                    self.rate = decoded.spec().rate();
                    let channels = decoded.spec().channels().count();
                    let mut samples = vec![0.; decoded.samples_interleaved()];
                    decoded.copy_to_slice_interleaved(&mut samples);
                    two_channels(samples, channels)
                }
            };
            if !samples.is_empty() {
                return Some(Piece { at, samples });
            }
        }
    }
}

fn decoder(track: &Track) -> Result<(Decoder, u32)> {
    let codec = match track.codec {
        Codec::Opus => {
            // Any Opus sound can be decoded for this rate and two channels.
            let channels = track.channels;
            if channels > 2 {
                return Err("more than two channels in this kind of sound are not supported".into());
            }
            let decoder = rusty_opus::OpusDecoder::new(48_000, 2).map_err(|e| format!("{e:?}"))?;
            return Ok((Decoder::Opus(Box::new(decoder)), 48_000));
        }
        Codec::Aac => CODEC_ID_AAC,
        Codec::Flac => CODEC_ID_FLAC,
        Codec::Mp3 => CODEC_ID_MP3,
        _ => CODEC_ID_VORBIS,
    };
    let mut about = AudioCodecParameters::new();
    about.for_codec(codec).with_sample_rate(track.rate);
    let config = match track.codec {
        Codec::Vorbis => vorbis(&track.config).ok_or("its settings are damaged")?,
        // The settings follow a name and the head of a block.
        Codec::Flac => track.config.get(8..42).ok_or("its settings are damaged")?.to_vec(),
        _ => track.config.clone(),
    };
    if !config.is_empty() {
        about.with_extra_data(config.into());
    }
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&about, &AudioDecoderOptions::default())
        .map_err(|error| error.to_string())?;
    Ok((Decoder::Other(decoder), track.rate))
}

/// Of the three parts of the settings, the decoder wants the first and the last.
fn vorbis(data: &[u8]) -> Option<Vec<u8>> {
    let mut at = 1;
    let mut length = || {
        let mut sum = 0;
        loop {
            let byte = *data.get(at)? as usize;
            at += 1;
            sum += byte;
            if byte < 255 {
                return Some(sum);
            }
        }
    };
    let (first, second) = (length()?, length()?);
    Some([data.get(at..at + first)?, data.get(at + first + second..)?].concat())
}

fn two_channels(samples: Vec<f32>, channels: usize) -> Vec<f32> {
    match channels {
        0 => vec![],
        1 => samples.iter().flat_map(|sample| [*sample; 2]).collect(),
        2 => samples,
        // Left, right, center, deep, and more pairs. Speech is in the center.
        _ => {
            let mix = |all: &[f32]| {
                let others = |first: usize| all.iter().skip(first).step_by(2).sum::<f32>();
                let side = |own: usize| (all[own] + all[2] * 0.7 + others(4 + own) * 0.7) * 0.5;
                [side(0), side(1)]
            };
            samples.chunks_exact(channels).flat_map(mix).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All fixtures have the same tone of 440 Hz for 2 seconds.
    #[test]
    fn every_kind_of_sound() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for name in ["h264.mp4", "h264.mkv", "pieces.mp4", "h265.mp4", "vp8.webm", "vp9.webm", "av1.mkv"] {
            let track = crate::container::open(&folder.join(name)).unwrap().1.expect("sound");
            let mut sound = Sound::new(track).unwrap();
            for start in [0., 1.] {
                sound.seek(start);
                let first = sound.next().expect("a piece");
                assert!((first.at - start).abs() < 0.1, "{name} starts at {}", first.at);
                let mut left: Vec<f32> = first.samples.iter().step_by(2).copied().collect();
                while let Some(piece) = sound.next() {
                    left.extend(piece.samples.iter().step_by(2));
                }
                let seconds = left.len() as f64 / sound.rate as f64;
                assert!((seconds - (2. - start)).abs() < 0.15, "{name} has {seconds} s after {start}");
                // A tenth of a second in the middle of the rest.
                let part = &left[left.len() / 2..][..sound.rate as usize / 10];
                let waves = part.windows(2).filter(|pair| pair[0] < 0. && pair[1] >= 0.).count();
                assert!((43..=45).contains(&waves), "{name} has {waves} waves");
                let loudest = part.iter().copied().fold(0., f32::max);
                assert!((0.08..0.2).contains(&loudest), "{name} has {loudest}");
            }
        }
    }
}
