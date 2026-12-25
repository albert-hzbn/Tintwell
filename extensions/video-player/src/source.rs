//! Turns the packets of a video into pictures.

use re_rav1d::dav1d::{self, PixelLayout, PlanarImageComponent};

use crate::container::{Codec, Packet, Result, Track};

/// Larger pictures than this are refused. It is more than 8K has.
const MOST_PIXELS: usize = 36_000_000;
/// A file whose first packets give no picture is given up.
const MOST_FAILURES: usize = 200;
/// How often a decoder that is full is asked to go on.
const MOST_TRIES: usize = 100;

/// A picture with 8 bits for each brightness and color.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Brightness, blue and red.
    pub planes: [Vec<u8>; 3],
    pub strides: [usize; 3],
    /// How many pixels share a color, as a power of two, in both directions.
    pub shared: (u32, u32),
    /// When to show it, in seconds.
    pub at: f64,
}

enum Decoder {
    H264(Box<rusty_h264::Decoder>),
    H265(Box<rusty_h265::Decoder>),
    Vp8(Box<vp8_decoder::Decoder>),
    Vp9(Box<rusty_vp9::Vp9Decoder>),
    Av1(Box<dav1d::Decoder>),
}

/// Gives pictures in the order in which they are shown.
pub struct Pictures {
    pub track: Track,
    decoder: Decoder,
    /// The settings that containers keep apart from the packets, as the decoder wants them.
    head: Vec<u8>,
    needs_head: bool,
    /// How many bytes tell the length of a part of a packet.
    length_size: usize,
    /// Pictures that wait for those before them, and how many have to wait.
    waiting: Vec<Picture>,
    depth: usize,
    ended: bool,
    failures: usize,
    /// The last problem, in case nothing can be shown.
    pub problem: Option<String>,
}

impl Pictures {
    pub fn new(track: Track) -> Result<Pictures> {
        let (head, length_size) = settings(track.codec, &track.config);
        Ok(Pictures {
            decoder: decoder(track.codec)?,
            head,
            needs_head: true,
            length_size,
            waiting: vec![],
            // Other decoders bring pictures in order by themselves.
            depth: if track.codec == Codec::H264 { track.disorder() } else { 0 },
            track,
            ended: false,
            failures: 0,
            problem: None,
        })
    }

    /// Goes to the last picture until a time that needs none before it.
    pub fn seek(&mut self, seconds: f64) {
        self.track.seek(seconds, true);
        self.start_over();
    }

    /// Leaves out pictures if one between here and a time needs none before it.
    pub fn catch_up(&mut self, seconds: f64) {
        if self.track.skip(seconds) {
            self.start_over();
        }
    }

    fn start_over(&mut self) {
        if let Ok(decoder) = decoder(self.track.codec) {
            self.decoder = decoder;
        }
        self.needs_head = true;
        self.waiting.clear();
        self.ended = false;
        self.failures = 0;
    }

    pub fn next(&mut self) -> Option<Picture> {
        loop {
            if self.waiting.len() > self.depth || self.ended {
                let first = (0..self.waiting.len())
                    .min_by(|a, b| self.waiting[*a].at.total_cmp(&self.waiting[*b].at))?;
                return Some(self.waiting.swap_remove(first));
            }
            match self.track.next().filter(|_| self.failures < MOST_FAILURES) {
                Some(packet) => self.decode(packet),
                None => self.finish(),
            }
        }
    }

    fn finish(&mut self) {
        self.ended = true;
        if let Decoder::H265(decoder) = &mut self.decoder {
            decoder.flush();
        }
        self.collect(0.);
    }

    fn decode(&mut self, packet: Packet) {
        let Packet { at, mut data } = packet;
        self.failures += 1;
        if matches!(self.decoder, Decoder::H264(_) | Decoder::H265(_)) {
            let mut plain = if self.needs_head { self.head.clone() } else { vec![] };
            for part in parts(&data, self.length_size) {
                plain.extend([0, 0, 0, 1]);
                plain.extend(part);
            }
            data = plain;
        }
        let head = if self.needs_head { self.head.clone() } else { vec![] };
        self.needs_head = false;
        let mut found = vec![];
        let mut is_stuck = false;
        let stamp = Some((at * 1e6) as i64);
        let result = match &mut self.decoder {
            Decoder::H264(decoder) => match decoder.decode(&data) {
                Ok(Some(frame)) => {
                    let half = frame.width.div_ceil(2);
                    let picture = Picture {
                        width: frame.width,
                        height: frame.height,
                        planes: [frame.y, frame.u, frame.v],
                        strides: [frame.width, half, half],
                        shared: (1, 1),
                        at,
                    };
                    self.add(picture);
                    Ok(())
                }
                Ok(None) => Ok(()),
                Err(error) => Err(format!("{error:?}")),
            },
            Decoder::H265(decoder) => decoder.push_annexb(&data, stamp).map_err(|e| e.to_string()),
            Decoder::Vp9(decoder) => decoder.push(&data, stamp).map_err(|e| e.to_string()),
            Decoder::Vp8(decoder) => match decoder.decode(&data) {
                Ok(Some(frame)) => {
                    let (width, height) = (frame.width as usize, frame.height as usize);
                    let half = width.div_ceil(2);
                    let all = frame.to_i420();
                    let (y, colors) = all.split_at(width * height);
                    let (u, v) = colors.split_at(half * height.div_ceil(2));
                    let planes = [y.to_vec(), u.to_vec(), v.to_vec()];
                    self.add(Picture {
                        width,
                        height,
                        planes,
                        strides: [width, half, half],
                        shared: (1, 1),
                        at,
                    });
                    Ok(())
                }
                Ok(None) => Ok(()),
                Err(error) => Err(format!("{error:?}")),
            },
            Decoder::Av1(decoder) => {
                if !head.is_empty() {
                    data = [head, data].concat();
                }
                let mut result = decoder.send_data(data, None, stamp, None);
                // It takes the rest once there is space for more pictures.
                for _ in 0..MOST_TRIES {
                    if !matches!(result, Err(dav1d::Error::Again)) {
                        break;
                    }
                    match decoder.get_picture() {
                        Ok(picture) => found.push(from_av1(&picture, at)),
                        Err(dav1d::Error::Again) => {}
                        // Only this picture is lost. It still has the rest of the packet, and panics if it gets
                        // another one before that.
                        Err(error) => self.problem = Some(error.to_string()),
                    }
                    result = decoder.send_pending_data();
                }
                if matches!(result, Err(dav1d::Error::Again)) {
                    is_stuck = true;
                }
                result.map_err(|error| error.to_string())
            }
        };
        if let Err(problem) = result {
            self.problem = Some(problem);
        }
        found.into_iter().for_each(|picture| self.add(picture));
        if is_stuck && let Ok(decoder) = decoder(self.track.codec) {
            self.decoder = decoder;
            self.needs_head = true;
        }
        self.collect(at);
    }

    /// Takes the pictures out of those decoders that keep them.
    fn collect(&mut self, at: f64) {
        let mut found = vec![];
        let mut problem = None;
        match &mut self.decoder {
            Decoder::H265(decoder) => {
                while let Ok(frame) = decoder.next_frame() {
                    found.push(from_h265(&frame, at));
                }
            }
            Decoder::Vp9(decoder) => loop {
                match decoder.next_frame() {
                    Ok(frame) => found.push(from_vp9(frame, at)),
                    Err(rusty_vp9::Error::Again | rusty_vp9::Error::Eof) => break,
                    Err(error) => {
                        problem = Some(error.to_string());
                        break;
                    }
                }
            },
            Decoder::Av1(decoder) => {
                while let Ok(picture) = decoder.get_picture() {
                    found.push(from_av1(&picture, at));
                    if !self.ended {
                        break;
                    }
                }
            }
            _ => {}
        }
        self.problem = problem.or(self.problem.take());
        found.into_iter().for_each(|picture| self.add(picture));
    }

    fn add(&mut self, picture: Picture) {
        self.failures = 0;
        if picture.width * picture.height > MOST_PIXELS || picture.width * picture.height == 0 {
            self.problem = Some(format!("{} × {} pixels are too many", picture.width, picture.height));
        } else {
            self.waiting.push(picture);
        }
    }
}

fn decoder(codec: Codec) -> Result<Decoder> {
    Ok(match codec {
        Codec::H264 => Decoder::H264(Box::new(rusty_h264::Decoder::new())),
        Codec::H265 => Decoder::H265(Box::new(rusty_h265::Decoder::new())),
        Codec::Vp8 => Decoder::Vp8(Box::new(vp8_decoder::Decoder::new())),
        Codec::Vp9 => Decoder::Vp9(Box::new(rusty_vp9::Vp9Decoder::new())),
        Codec::Av1 => {
            let mut settings = dav1d::Settings::new();
            settings.set_frame_size_limit(MOST_PIXELS as u32);
            // Every picture that is worked on at the same time takes memory.
            settings.set_max_frame_delay(4);
            let decoder = dav1d::Decoder::with_settings(&settings).map_err(|error| error.to_string())?;
            Decoder::Av1(Box::new(decoder))
        }
        _ => return Err("its kind of pictures is not supported".into()),
    })
}

/// The parts of a packet, each after its length.
fn parts(mut data: &[u8], length_size: usize) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let length = data.get(..length_size)?.iter().fold(0, |sum, byte| sum << 8 | *byte as usize);
        let part = data.get(length_size..)?.get(..length)?;
        data = &data[length_size + length..];
        Some(part)
    })
}

/// What the container says about the stream, for the decoder, and the size of the lengths in packets.
fn settings(codec: Codec, data: &[u8]) -> (Vec<u8>, usize) {
    let mut head = vec![];
    let mut take = |mut at: usize, count: usize| {
        for _ in 0..count {
            let Some(length) = data.get(at..at + 2) else { return at };
            let length = u16::from_be_bytes([length[0], length[1]]) as usize;
            let Some(part) = data.get(at + 2..at + 2 + length) else { return at };
            head.extend([0, 0, 0, 1]);
            head.extend(part);
            at += 2 + length;
        }
        at
    };
    match (codec, data) {
        (Codec::H264, [_, _, _, _, size, count, ..]) => {
            let at = take(6, *count as usize & 31);
            take(at + 1, data.get(at).map_or(0, |count| *count as usize));
            (head, (*size as usize & 3) + 1)
        }
        (Codec::H265, data) if data.len() > 22 => {
            let mut at = 23;
            for _ in 0..data[22] {
                let Some(count) = data.get(at + 1..at + 3) else { break };
                at = take(at + 3, u16::from_be_bytes([count[0], count[1]]) as usize);
            }
            (head, (data[21] as usize & 3) + 1)
        }
        (Codec::Av1, data) => (data.get(4..).unwrap_or_default().to_vec(), 4),
        _ => (head, 4),
    }
}

fn narrow(samples: &[u16], bits: u32) -> Vec<u8> {
    let shift = bits.saturating_sub(8);
    samples.iter().map(|sample| (sample >> shift) as u8).collect()
}

fn from_h265(frame: &rusty_h265::Frame, at: f64) -> Picture {
    let picture = &frame.picture;
    let (left, top, width, height) = picture.crop;
    let shared = match picture.chroma_format_idc {
        0 | 1 => (1, 1),
        2 => (1, 0),
        _ => (0, 0),
    };
    let cut = |index: usize, bits: u8| {
        let plane = &picture.planes[index];
        let (x, y) = if index == 0 { (0, 0) } else { shared };
        let (left, top) = (left >> x, top >> y);
        let (width, height) = (width.div_ceil(1 << x), height.div_ceil(1 << y));
        let rows =
            (top..top + height).filter_map(|y| plane.data.get(y * plane.stride + left..)?.get(..width));
        rows.flat_map(|row| narrow(row, bits as u32)).collect::<Vec<u8>>()
    };
    let gray = picture.chroma_format_idc == 0;
    let half = width.div_ceil(1 << shared.0);
    let empty = || vec![128; half * height.div_ceil(1 << shared.1)];
    let color = |index| if gray { empty() } else { cut(index, picture.bit_depth_chroma) };
    Picture {
        width,
        height,
        planes: [cut(0, picture.bit_depth_luma), color(1), color(2)],
        strides: [width, half, half],
        shared,
        at: frame.pts.map_or(at, |pts| pts as f64 / 1e6),
    }
}

fn from_vp9(frame: rusty_vp9::DecodedFrame, at: f64) -> Picture {
    let mut planes = frame.planes.into_iter();
    let mut strides = [0, 1, 2].map(|i| frame.strides.get(i).copied().unwrap_or(0));
    let mut plane = || {
        let bytes = planes.next().unwrap_or_default();
        if frame.bit_depth == 8 {
            return bytes;
        }
        let (pairs, _) = bytes.as_chunks::<2>();
        narrow(&pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect::<Vec<_>>(), frame.bit_depth)
    };
    let planes = [plane(), plane(), plane()];
    if frame.bit_depth != 8 {
        strides = strides.map(|stride| stride / 2);
    }
    Picture {
        width: frame.width as usize,
        height: frame.height as usize,
        planes,
        strides,
        shared: (frame.subsampling_x, frame.subsampling_y),
        at: frame.pts.map_or(at, |pts| pts as f64 / 1e6),
    }
}

fn from_av1(picture: &dav1d::Picture, at: f64) -> Picture {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let shared = match picture.pixel_layout() {
        PixelLayout::I400 | PixelLayout::I420 => (1, 1),
        PixelLayout::I422 => (1, 0),
        PixelLayout::I444 => (0, 0),
    };
    let bits = picture.bits_per_component().map_or(8, |bits| bits.0 as u32);
    let plane = |component, width: usize, height: usize| {
        let stride = picture.stride(component) as usize;
        let data = picture.plane(component);
        let rows = data.chunks(stride.max(1)).take(height);
        if bits == 8 {
            return rows.flat_map(|row| &row[..width]).copied().collect::<Vec<u8>>();
        }
        rows.flat_map(|row| row[..width * 2].as_chunks::<2>().0)
            .map(|pair| (u16::from_ne_bytes(*pair) >> (bits - 8)) as u8)
            .collect()
    };
    let (half, lower) = (width.div_ceil(1 << shared.0), height.div_ceil(1 << shared.1));
    let color = |component| match picture.pixel_layout() {
        PixelLayout::I400 => vec![128; half * lower],
        _ => plane(component, half, lower),
    };
    Picture {
        width,
        height,
        planes: [
            plane(PlanarImageComponent::Y, width, height),
            color(PlanarImageComponent::U),
            color(PlanarImageComponent::V),
        ],
        strides: [width, half, half],
        shared,
        at: picture.timestamp().map_or(at, |stamp| stamp as f64 / 1e6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compares with what another program decoded: `CLIPS=folder cargo test --release -p video-player
    /// -- --ignored --nocapture`. Beside `x.mp4` is `x.mp4.yuv`, with 8 bits and shared colors.
    #[test]
    #[ignore = "needs files"]
    fn the_same_as_another_decoder() {
        let mut paths: Vec<_> =
            std::fs::read_dir(std::env::var("CLIPS").unwrap()).unwrap().map(|e| e.unwrap().path()).collect();
        paths.sort();
        for path in paths.iter().filter(|p| p.extension().is_none_or(|e| e != "yuv")) {
            let track = crate::container::open(path).unwrap().0;
            let mut pictures = Pictures::new(track).unwrap();
            let raw = std::fs::read(format!("{}.yuv", path.display())).unwrap_or_default();
            let start = std::time::Instant::now();
            let (mut count, mut same, mut spent, mut worst) = (0, 0, 0., 0u8);
            let mut last = f64::MIN;
            while let Some(picture) = pictures.next() {
                spent = start.elapsed().as_secs_f64();
                assert!(picture.at > last, "{path:?}: {} after {last}", picture.at);
                last = picture.at;
                let size = picture.width * picture.height * 3 / 2;
                if let Some(wanted) = raw.get(count * size..(count + 1) * size).filter(|_| count % 15 == 0) {
                    let all = picture.planes.concat();
                    let most = all.iter().zip(wanted).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                    worst = worst.max(most);
                    same += (all == wanted) as usize;
                }
                count += 1;
            }
            println!(
                "{:?}: {count} pictures, {:.0} a second, {:.1} s, exact {same} of {}, largest difference {worst}, {:?}",
                path.file_name().unwrap(),
                count as f64 / spent,
                pictures.track.duration,
                count.div_ceil(15),
                pictures.problem
            );
        }
    }

    #[test]
    fn a_damaged_video_goes_on_after_the_damage() {
        let mut bytes = std::fs::read("tests/fixtures/av1.mkv").unwrap();
        bytes.iter_mut().skip(5003).step_by(5003).for_each(|byte| *byte ^= 0x55);
        let path = std::env::temp_dir().join(format!("damaged-{}.mkv", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let track = crate::container::open(&path).unwrap().0;
        std::fs::remove_file(&path).unwrap();
        let mut pictures = Pictures::new(track).unwrap();
        let times: Vec<f64> = std::iter::from_fn(|| pictures.next()).map(|picture| picture.at).collect();
        assert!(times.last().is_some_and(|last| *last > 1.), "{times:?}");
    }
}
