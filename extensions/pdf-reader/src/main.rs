//! Shows PDF files in the editor. The `hayro` crate does the drawing, entirely in safe Rust.

mod text;

use std::sync::Arc;

use extension::{Answer, Ask, Page, Session, serve};
use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_interpret::InterpreterSettings,
    hayro_syntax::{DecryptionError, LoadPdfError, Pdf, page::Page as PdfPage},
    render,
    vello_cpu::color::palette::css::WHITE,
};

/// The cache of fonts and glyphs only ever grows, so it starts over after this many pages.
const PAGES_PER_CACHE: usize = 40;

fn main() {
    serve(view);
}

fn view(session: Session) {
    let data = match std::fs::read(session.path) {
        Ok(data) => data,
        Err(error) => return session.refuse(error),
    };
    let pdf = match Pdf::new_with_password(Arc::new(data), session.password) {
        Ok(pdf) => pdf,
        Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected)) => return session.needs_password(),
        Err(LoadPdfError::Decryption(error)) => return session.refuse(error),
        Err(LoadPdfError::Invalid) => return session.refuse("this is not a PDF file, or it is damaged"),
    };
    let pages = pdf.pages();
    if pages.is_empty() {
        return session.refuse("this PDF file has no pages");
    }
    let size = |page: &PdfPage| {
        let (width, height) = page.render_dimensions();
        Page { width: width.max(1.), height: height.max(1.) }
    };
    let sizes = pages.iter().map(size).collect();
    let settings = InterpreterSettings::default();
    let mut cache = RenderCache::new();
    let mut drawn = 0;
    session.show(sizes, |ask| match ask {
        Ask::Draw { page, width, height } => {
            drawn += 1;
            if drawn % PAGES_PER_CACHE == 0 {
                cache = RenderCache::new();
            }
            draw(&pages[page], &cache, &settings, width, height)
        }
        Ask::Text { page } => Answer::Text(text::of(&pages[page], &settings)),
        _ => Answer::failed("not supported"),
    });
}

fn draw<'a>(
    page: &'a PdfPage<'a>,
    cache: &RenderCache<'a>,
    settings: &InterpreterSettings,
    width: u32,
    height: u32,
) -> Answer {
    let (page_width, page_height) = page.render_dimensions();
    // A little more, so that rounding down does not lose a row of pixels.
    let scale = |pixels: u32, size: f32| (pixels.clamp(1, 16_000) as f32 + 0.01) / size.max(1.);
    let size = PixmapSettings {
        x_scale: scale(width, page_width),
        y_scale: scale(height, page_height),
        bg_color: WHITE,
    };
    let picture = render(page, cache, settings, &RenderSettings::default(), &size);
    let (width, height) = (picture.width() as u32, picture.height() as u32);
    // The page is opaque, so it makes no difference that these are multiplied with the opacity.
    let pixels = picture.data().iter().flat_map(|p| [p.b, p.g, p.r, p.a]).collect();
    Answer::Drawn { width, height, pixels }
}
