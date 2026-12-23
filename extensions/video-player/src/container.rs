//! Finds the tracks of a video file, and their packets.

use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

use containr::{Error, TrackKind, mkv, mp4};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Codec {
    H264,
    H265,
    Vp8,
    Vp9,
    Av1,
    Aac,
    Flac,
    Mp3,
    Opus,
    Vorbis,
}

/// Where a packet is in the file.
#[derive(Clone, Copy)]
struct Entry {
    offset: u64,
    size: u32,
    /// In seconds.
    at: f64,
    /// Whether decoding can start here.
    is_start: bool,
}

pub struct Packet {
    pub at: f64,
    pub data: Vec<u8>,
}

enum Reader {
    Plain(File),
    /// Packets can be stored in ways that only this knows.
    Matroska(Box<mkv::Demuxer<BufReader<File>>>, Vec<containr::Packet>),
}

/// One track of a file. Every one reads the file by itself, so that none waits for another.
pub struct Track {
    reader: Reader,
    entries: Vec<Entry>,
    next: usize,
    pub codec: Codec,
    /// What the decoder has to know, in the form of the container.
    pub config: Vec<u8>,
    /// In seconds.
    pub duration: f64,
    /// Samples per second and channels of sound.
    pub rate: u32,
    pub channels: usize,
    /// How often the picture has to be turned right by 90 degrees.
    pub turns: usize,
    /// How much wider than high a pixel is.
    pub stretch: f64,
}

/// The track with the pictures, and the one with the sound if it can be played.
pub fn open(path: &Path) -> Result<(Track, Option<Track>)> {
    let mut start = [0; 4];
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    file.read_exact(&mut start).map_err(|_| "the file is empty or damaged".to_owned())?;
    let tracks = if start == [0x1a, 0x45, 0xdf, 0xa3] { matroska(path)? } else { mp4(path)? };
    let is_picture =
        |t: &Track| matches!(t.codec, Codec::H264 | Codec::H265 | Codec::Vp8 | Codec::Vp9 | Codec::Av1);
    let (pictures, sounds): (Vec<_>, Vec<_>) =
        tracks.into_iter().filter(|t| !t.entries.is_empty()).partition(is_picture);
    let pictures = pictures.into_iter().next().ok_or("it has no pictures of a kind that is supported")?;
    Ok((pictures, sounds.into_iter().next()))
}

fn text(error: Error) -> String {
    format!("it is not a video of a known kind, or it is damaged ({error})")
}

fn matroska(path: &Path) -> Result<Vec<Track>> {
    let demuxer = mkv::Demuxer::open_path(path).map_err(text)?;
    let info = demuxer.info();
    let tick = info.timestamp_scale as f64 / 1e9;
    let whole = info.duration.map(|ticks| ticks * tick);
    let mut found = vec![];
    for track in demuxer.tracks() {
        let Some(own) = &track.matroska else { continue };
        let codec = match own.codec_id.as_str() {
            "V_MPEG4/ISO/AVC" => Codec::H264,
            "V_MPEGH/ISO/HEVC" => Codec::H265,
            "V_VP8" => Codec::Vp8,
            "V_VP9" => Codec::Vp9,
            "V_AV1" => Codec::Av1,
            "A_FLAC" => Codec::Flac,
            "A_MPEG/L3" => Codec::Mp3,
            "A_OPUS" => Codec::Opus,
            "A_VORBIS" => Codec::Vorbis,
            id if id.starts_with("A_AAC") => Codec::Aac,
            _ => continue,
        };
        if !own.content_decoded {
            continue;
        }
        let packets: Vec<_> = demuxer.track_packets(track.id).map_err(text)?.map_while(|p| p.ok()).collect();
        // Sound starts with some samples that are not meant to be heard.
        let early = own.codec_delay as f64 / 1e9;
        let entries: Vec<_> = packets
            .iter()
            .map(|p| Entry {
                offset: p.offset,
                size: p.size,
                at: p.pts as f64 * tick - early,
                is_start: p.sync,
            })
            .collect();
        let turns = own.video.as_ref().and_then(|v| v.projection.as_ref()).map_or(0., |p| -p.pose_roll / 90.);
        let stretch = own.video.as_ref().and_then(|v| {
            let (width, height) = (v.display_width? as f64, v.display_height? as f64);
            Some(width / height * v.pixel_height as f64 / v.pixel_width as f64)
        });
        let reader = mkv::Demuxer::open_path(path).map_err(text)?;
        found.push(Track {
            reader: Reader::Matroska(Box::new(reader), packets),
            duration: whole.unwrap_or(end(&entries)),
            entries,
            next: 0,
            codec,
            config: own.codec_private.clone().unwrap_or_default(),
            rate: own.audio.as_ref().map_or(0, |a| a.sampling_frequency as u32),
            channels: own.audio.as_ref().map_or(0, |a| a.channels as usize),
            turns: (turns.round() as i64).rem_euclid(4) as usize,
            stretch: sensible(stretch),
        });
    }
    Ok(found)
}

/// When the last packet ends, if it takes as long as the others.
fn end(entries: &[Entry]) -> f64 {
    let last = entries.iter().map(|e| e.at).fold(0., f64::max);
    let first = entries.iter().map(|e| e.at).fold(last, f64::min);
    last + (last - first) / entries.len().saturating_sub(1).max(1) as f64
}

fn sensible(stretch: Option<f64>) -> f64 {
    stretch.filter(|s| (0.2..5.).contains(s)).unwrap_or(1.)
}

/// How often a matrix turns right by 90 degrees.
fn turns(a: i32, b: i32) -> usize {
    match (a.signum(), b.signum()) {
        (0, 1) => 1,
        (-1, 0) => 2,
        (0, -1) => 3,
        _ => 0,
    }
}

fn mp4(path: &Path) -> Result<Vec<Track>> {
    let demuxer = match mp4::Demuxer::open_path(path) {
        Ok(demuxer) => demuxer,
        Err(error) if is_fragmented(&error) => return fragmented(path),
        Err(error) => return Err(text(error)),
    };
    let mut found = vec![];
    for track in demuxer.tracks() {
        let Some(sample) = track.sample_entries.first() else { continue };
        let mut config = sample.codec_config.as_ref().map_or(vec![], |c| c.bytes().to_vec());
        let codec = match (&sample.fourcc.bytes(), track.kind) {
            (b"avc1" | b"avc3", _) => Codec::H264,
            (b"hvc1" | b"hev1", _) => Codec::H265,
            (b"vp08", _) => Codec::Vp8,
            (b"vp09", _) => Codec::Vp9,
            (b"av01", _) => Codec::Av1,
            (b"Opus", _) => Codec::Opus,
            (b".mp3", _) => Codec::Mp3,
            (b"mp4a", TrackKind::Audio) => {
                let (kind, inside) = descriptor(&config);
                config = inside;
                // MPEG-1 and MPEG-2 sound.
                if matches!(kind, 0x69 | 0x6b) { Codec::Mp3 } else { Codec::Aac }
            }
            _ => continue,
        };
        let tick = track.timebase.num as f64 / track.timebase.den.max(1) as f64;
        // The first edit says when the track starts, and which part of it comes first.
        let edits = &track.edit_list;
        let movie = edits.movie_timescale.max(1) as f64;
        let wait: f64 = edits
            .entries
            .iter()
            .take_while(|e| e.is_empty())
            .map(|e| e.segment_duration as f64 / movie)
            .sum();
        let skipped = edits.entries.iter().find(|e| !e.is_empty()).map_or(0., |e| e.media_time as f64 * tick);
        let packets = demuxer.track_packets(track.id).map_err(text)?;
        let entries: Vec<_> = packets
            .map_while(|p| p.ok())
            .map(|p| Entry {
                offset: p.offset,
                size: p.size,
                at: p.pts as f64 * tick - skipped + wait,
                is_start: p.sync,
            })
            .collect();
        let sound = sample.audio;
        let aspect = sample.video.and_then(|v| v.pixel_aspect);
        found.push(Track {
            reader: Reader::Plain(File::open(path).map_err(|error| error.to_string())?),
            duration: end(&entries),
            entries,
            next: 0,
            codec,
            config,
            rate: sound.map_or(0, |s| s.sample_rate),
            channels: sound.map_or(0, |s| s.channels as usize),
            turns: turns(track.matrix[0], track.matrix[1]),
            stretch: sensible(aspect.map(|a| a.h_spacing as f64 / a.v_spacing as f64)),
        });
    }
    Ok(found)
}

fn is_fragmented(error: &Error) -> bool {
    match error {
        Error::Fragmented { .. } => true,
        Error::InFile { source, .. } => is_fragmented(source),
        _ => false,
    }
}

/// Files that were written piece by piece, like those of some recorders.
fn fragmented(path: &Path) -> Result<Vec<Track>> {
    use re_mp4::StsdBoxContent as Kind;
    let file = File::open(path).map_err(|error| error.to_string())?;
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    let damaged = |error: re_mp4::Error| format!("it is damaged ({error})");
    let movie = re_mp4::Mp4::read(BufReader::new(file), length).map_err(damaged)?;
    let mut found = vec![];
    for track in movie.tracks().values() {
        let described = track.trak(&movie);
        let mut config = track.raw_codec_config(&movie).unwrap_or_default();
        let (mut rate, mut channels) = (0, 0);
        let codec = match &described.mdia.minf.stbl.stsd.contents {
            Kind::Avc1(_) => Codec::H264,
            Kind::Hvc1(_) | Kind::Hev1(_) => Codec::H265,
            Kind::Vp08(_) => Codec::Vp8,
            Kind::Vp09(_) => Codec::Vp9,
            Kind::Av01(_) => Codec::Av1,
            Kind::Mp4a(sound) => {
                let Some(about) = &sound.esds else { continue };
                let about = &about.es_desc.dec_config.dec_specific;
                let packed = (about.profile as u16) << 11
                    | (about.freq_index as u16) << 7
                    | (about.chan_conf as u16) << 3;
                config = packed.to_be_bytes().to_vec();
                (rate, channels) = (sound.samplerate.value() as u32, sound.channelcount as usize);
                Codec::Aac
            }
            _ => continue,
        };
        // What the first edit leaves out, unless the file does not say it. Then the first picture is at 0.
        let edits = described.edts.as_ref().and_then(|e| e.elst.as_ref()).map_or(&[][..], |e| &e.entries);
        let earliest = track.samples.iter().map(|s| s.composition_timestamp).min().unwrap_or(0);
        let skipped = edits
            .iter()
            .map(|e| e.media_time)
            .find(|time| *time < u32::MAX as u64)
            .map_or(earliest, |time| time as i64);
        let seconds = |s: &re_mp4::Sample, time: i64| (time - skipped) as f64 / s.timescale.max(1) as f64;
        let entries: Vec<_> = track
            .samples
            .iter()
            .map(|s| Entry {
                offset: s.offset,
                size: s.size as u32,
                at: seconds(s, s.composition_timestamp),
                is_start: s.is_sync,
            })
            .collect();
        let end = track.samples.iter().map(|s| seconds(s, s.composition_timestamp + s.duration as i64));
        found.push(Track {
            reader: Reader::Plain(File::open(path).map_err(|error| error.to_string())?),
            duration: end.fold(0., f64::max),
            entries,
            next: 0,
            codec,
            config,
            rate,
            channels,
            turns: turns(described.tkhd.matrix.a, described.tkhd.matrix.b),
            stretch: 1.,
        });
    }
    Ok(found)
}

/// The kind of sound in an `esds` box, and the settings for its decoder.
fn descriptor(data: &[u8]) -> (u8, Vec<u8>) {
    let mut at = 4;
    let mut kind = 0;
    while let Some(tag) = data.get(at) {
        at += 1;
        let mut length = 0;
        while let Some(byte) = data.get(at) {
            at += 1;
            length = length << 7 | (*byte as usize & 127);
            if byte & 128 == 0 {
                break;
            }
        }
        match tag {
            // These hold the others.
            3 => {
                let flags = data.get(at + 2).copied().unwrap_or(0);
                at += 3;
                at += if flags & 0x80 != 0 { 2 } else { 0 };
                at += if flags & 0x40 != 0 { 1 + data.get(at).map_or(0, |n| *n as usize) } else { 0 };
                at += if flags & 0x20 != 0 { 2 } else { 0 };
            }
            4 => {
                kind = data.get(at).copied().unwrap_or(0);
                at += 13;
            }
            5 => return (kind, data.get(at..at + length).unwrap_or_default().to_vec()),
            _ => at += length,
        }
    }
    (kind, vec![])
}

impl Track {
    /// None at the end, or where the file is damaged.
    pub fn next(&mut self) -> Option<Packet> {
        let entry = *self.entries.get(self.next)?;
        let index = self.next;
        self.next += 1;
        let data = match &mut self.reader {
            Reader::Matroska(demuxer, packets) => demuxer.read_packet(&packets[index]).ok()?,
            Reader::Plain(file) => {
                file.seek(SeekFrom::Start(entry.offset)).ok()?;
                let mut data = vec![];
                // Grows with what is there, whatever size the file claims.
                file.take(entry.size as u64).read_to_end(&mut data).ok()?;
                if data.len() < entry.size as usize {
                    return None;
                }
                data
            }
        };
        Some(Packet { at: entry.at, data })
    }

    /// Goes to the last packet until a time, or the last of them with which decoding can start.
    pub fn seek(&mut self, seconds: f64, from_start: bool) {
        let fits = |e: &Entry| e.at <= seconds + 0.001 && (e.is_start || !from_start);
        self.next = self.entries.iter().rposition(fits).unwrap_or(0);
    }

    /// Goes ahead to where decoding can start, not later than a time. False if there is no such place.
    pub fn skip(&mut self, seconds: f64) -> bool {
        let ahead = self.entries.get(self.next..).unwrap_or_default();
        let found = ahead.iter().rposition(|e| e.is_start && e.at <= seconds);
        self.next += found.unwrap_or(0);
        found.is_some()
    }

    /// How many later pictures come before one in the file, at most.
    pub fn disorder(&self) -> usize {
        let later = |i: usize| {
            let before = &self.entries[i.saturating_sub(32)..i];
            before.iter().filter(|e| e.at > self.entries[i].at).count()
        };
        (0..self.entries.len()).map(later).max().unwrap_or(0)
    }
}
