//! Reads images of all kinds.

use std::{
    io::Cursor,
    sync::Arc,
    time::{Duration, Instant},
};

use image::{
    AnimationDecoder, DynamicImage, Frames, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage,
    codecs::{gif::GifDecoder, ico::IcoDecoder, png::PngDecoder, webp::WebPDecoder},
};
use jxl_oxide::{EnumColourEncoding, JxlImage, RenderingIntent};
use resvg::usvg::fontdb::Database;
use resvg::usvg::{self, ImageHrefResolver, Tree};

/// A picture of this size takes half a gigabyte of memory.
const MOST_PIXELS: u64 = 130_000_000;
const MOST_FRAMES: usize = 10_000;
/// Counting the frames of a file ends after this time, and the picture then has only these.
const LONGEST_COUNT: Duration = Duration::from_secs(10);

pub type Result<T> = std::result::Result<T, String>;

pub enum Content {
    Still(RgbaImage),
    Moving(Box<Movie>),
    Drawing(Box<Tree>),
}

/// Finds out by the content what a file is, because names are often wrong. The ending of the name only
/// decides where the content does not tell.
pub fn read(data: Vec<u8>, ending: &str) -> Result<Content> {
    if data.is_empty() {
        return Err("the file is empty".into());
    }
    if data.starts_with(&[0xff, 0x0a]) || data.starts_with(b"\0\0\0\x0cJXL ") {
        return jpeg_xl(&data).map(Content::Still);
    }
    if data.get(4..8) == Some(b"ftyp") {
        return heif(&data).map(Content::Still);
    }
    let format = image::guess_format(&data).ok().or(match ending {
        "tga" => Some(ImageFormat::Tga),
        "cur" => Some(ImageFormat::Ico),
        _ => None,
    });
    match format {
        Some(format) => pixels(data.into(), format),
        None if ending == "svgz" || is_xml(&data) => drawing(&data),
        None => Err("this is not an image of a known kind, or it is damaged".into()),
    }
}

fn is_xml(data: &[u8]) -> bool {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    data.trim_ascii_start().starts_with(b"<")
}

fn check_size(width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 {
        return Err("the image is empty".into());
    }
    if width as u64 * height as u64 > MOST_PIXELS {
        return Err(format!("{width} × {height} pixels are too many"));
    }
    Ok(())
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    // Some kinds use 8 bytes for a pixel.
    limits.max_alloc = Some(MOST_PIXELS * 8);
    limits
}

fn pixels(data: Arc<[u8]>, format: ImageFormat) -> Result<Content> {
    if let Some(movie) = Movie::read(data.clone(), format)? {
        return Ok(Content::Moving(Box::new(movie)));
    }
    let text = |error: image::ImageError| error.to_string();
    if format == ImageFormat::Ico {
        // The general reader does not take mouse pointers, which are the same otherwise.
        return still(IcoDecoder::new(Cursor::new(data)).map_err(text)?);
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    reader.limits(limits());
    still(reader.into_decoder().map_err(text)?)
}

fn still(mut decoder: impl ImageDecoder) -> Result<Content> {
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    // Cameras save pictures as the sensor was held, and how to turn them.
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok(Content::Still(image.into_rgba8()))
}

fn heif(data: &[u8]) -> Result<RgbaImage> {
    let options = heifer::Options::new().with_max_pixels(MOST_PIXELS).with_fallback_to_coded_color(true);
    let image = heifer::decode_srgb_rgba8(data, &options).map_err(|error| error.to_string())?;
    check_size(image.width, image.height)?;
    RgbaImage::from_raw(image.width, image.height, image.data).ok_or_else(|| "it is damaged".into())
}

fn jpeg_xl(data: &[u8]) -> Result<RgbaImage> {
    let text = |error: Box<dyn std::error::Error + Send + Sync>| error.to_string();
    let mut image = JxlImage::builder().read(data).map_err(text)?;
    check_size(image.width(), image.height())?;
    image.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    if image.pixel_format().has_black() {
        return Err("it has colors for printing, which are not supported".into());
    }
    let render = image.render_frame(0).map_err(text)?;
    let mut stream = render.stream();
    let (width, height, channels) = (stream.width(), stream.height(), stream.channels() as usize);
    let mut samples = vec![0u8; width as usize * height as usize * channels];
    stream.write_to_buffer(&mut samples);
    let rgba = samples.chunks_exact(channels).flat_map(|pixel| match *pixel {
        [gray] => [gray, gray, gray, 255],
        [gray, opacity] => [gray, gray, gray, opacity],
        [red, green, blue] => [red, green, blue, 255],
        [red, green, blue, opacity, ..] => [red, green, blue, opacity],
        [] => [0; 4],
    });
    RgbaImage::from_raw(width, height, rgba.collect()).ok_or_else(|| "it is damaged".into())
}

fn drawing(data: &[u8]) -> Result<Content> {
    let mut options = usvg::Options {
        // Like in a browser, a drawing cannot bring in other files.
        image_href_resolver: ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    };
    // Looking for fonts takes a while, so only drawings with text wait for it. Compressed ones may have it.
    if data.starts_with(&[0x1f, 0x8b]) || data.windows(5).any(|w| w == b"<text" || w == b":text") {
        options.fontdb_mut().load_system_fonts();
        choose_fonts(options.fontdb_mut());
    }
    let tree = Tree::from_data(data, &options).map_err(|error| error.to_string())?;
    Ok(Content::Drawing(Box::new(tree)))
}

/// Says which installed fonts to use where a drawing wants just any font of a kind, or one that is missing.
/// Otherwise its text would not show on computers without the fonts of Windows.
fn choose_fonts(fonts: &mut Database) {
    let names: Vec<_> = fonts.faces().filter_map(|face| Some(face.families.first()?.0.clone())).collect();
    let choose = |wanted: &[&str]| {
        let installed = wanted.iter().find(|name| names.iter().any(|n| n == *name));
        installed.map(|name| name.to_string()).or(names.first().cloned()).unwrap_or_default()
    };
    let sans = ["Arial", "Helvetica", "Liberation Sans", "Noto Sans", "DejaVu Sans", "Ubuntu", "Cantarell"];
    let serif = ["Times New Roman", "Times", "Liberation Serif", "Noto Serif", "DejaVu Serif"];
    let mono = ["Courier New", "Menlo", "Liberation Mono", "Noto Sans Mono", "DejaVu Sans Mono"];
    fonts.set_sans_serif_family(choose(&sans));
    fonts.set_serif_family(choose(&[&serif[..], &sans].concat()));
    fonts.set_monospace_family(choose(&[&mono[..], &sans].concat()));
    fonts.set_cursive_family(choose(&[&["Comic Sans MS"], &sans[..]].concat()));
    fonts.set_fantasy_family(choose(&[&["Impact"], &sans[..]].concat()));
}

/// A picture that moves. Only one frame is in memory at a time. They depend on those before, so going
/// back means starting over.
pub struct Movie {
    data: Arc<[u8]>,
    format: ImageFormat,
    pub size: (u32, u32),
    /// How long each frame stays, in milliseconds.
    pub stays: Vec<u32>,
    frames: Frames<'static>,
    /// The number of the current frame, and the frame.
    current: Option<(usize, RgbaImage)>,
}

impl Movie {
    /// None if the picture does not move.
    fn read(data: Arc<[u8]>, format: ImageFormat) -> Result<Option<Movie>> {
        // Problems are reported when it is read as a picture that does not move.
        let Some((size, frames)) = Movie::start(&data, format) else { return Ok(None) };
        check_size(size.0, size.1)?;
        let start = Instant::now();
        // What comes before a damaged part can still be shown.
        let stays: Vec<u32> = frames
            .take(MOST_FRAMES)
            .take_while(|_| start.elapsed() < LONGEST_COUNT)
            .map_while(|frame| frame.ok())
            .map(|frame| {
                let (numerator, denominator) = frame.delay().numer_denom_ms();
                // Browsers do the same with pictures that want to move as fast as possible.
                match numerator / denominator.max(1) {
                    0..=10 => 100,
                    stays => stays,
                }
            })
            .collect();
        if stays.len() < 2 {
            return Ok(None);
        }
        let Some((_, frames)) = Movie::start(&data, format) else { return Ok(None) };
        Ok(Some(Movie { data, format, size, stays, frames, current: None }))
    }

    fn start(data: &Arc<[u8]>, format: ImageFormat) -> Option<((u32, u32), Frames<'static>)> {
        let data = Cursor::new(data.clone());
        match format {
            ImageFormat::Gif => {
                let mut decoder = GifDecoder::new(data).ok()?;
                decoder.set_limits(limits()).ok()?;
                Some((decoder.dimensions(), decoder.into_frames()))
            }
            ImageFormat::WebP => {
                let decoder = WebPDecoder::new(data).ok()?;
                let size = decoder.dimensions();
                decoder.has_animation().then(|| (size, decoder.into_frames()))
            }
            ImageFormat::Png => {
                let decoder = PngDecoder::with_limits(data, limits()).ok()?;
                let size = decoder.dimensions();
                decoder.is_apng().ok()?.then_some(())?;
                Some((size, decoder.apng().ok()?.into_frames()))
            }
            _ => None,
        }
    }

    pub fn frame(&mut self, index: usize) -> Result<&RgbaImage> {
        let damaged = || "the image is damaged".to_owned();
        if self.current.as_ref().is_some_and(|(at, _)| *at > index) {
            self.frames = Movie::start(&self.data, self.format).ok_or_else(damaged)?.1;
            self.current = None;
        }
        while self.current.as_ref().is_none_or(|(at, _)| *at < index) {
            let next = self.current.as_ref().map_or(0, |(at, _)| at + 1);
            let frame = self.frames.next().and_then(|frame| frame.ok()).ok_or_else(damaged)?;
            self.current = Some((next, frame.into_buffer()));
        }
        self.current.as_ref().map(|(_, frame)| frame).ok_or_else(damaged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use resvg::usvg::fontdb::{Family, Query};

    #[test]
    fn any_installed_font_will_do() {
        let mut all = Database::new();
        all.load_system_fonts();
        // With only one font, all kinds are that one.
        let Some(id) = all.faces().next().map(|face| face.id) else { return };
        let mut fonts = Database::new();
        all.with_face_data(id, |data, _| fonts.load_font_data(data.to_vec()));
        choose_fonts(&mut fonts);
        use Family::*;
        for family in [Serif, SansSerif, Monospace, Cursive, Fantasy] {
            let found = fonts.query(&Query { families: &[family], ..Default::default() });
            assert!(found.is_some(), "{family:?}");
        }
    }
}
