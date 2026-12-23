//! Draws an image in the size that the editor wants.

use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
};
use image::RgbaImage;
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::Tree,
};

use crate::decode::Result;

/// The squares behind transparent parts, in pixels.
const SQUARE: usize = 8;

/// An image in another size, as the editor wants the pixels.
pub fn image(image: &RgbaImage, size: (u32, u32)) -> Result<Vec<u8>> {
    if image.dimensions() == size {
        return Ok(finish(image.as_raw().clone(), size.0, false));
    }
    let (width, height) = image.dimensions();
    let from = ImageRef::new(width, height, image.as_raw(), PixelType::U8x4).map_err(|e| e.to_string())?;
    let mut to = Image::new(size.0, size.1, PixelType::U8x4);
    // Enlarged a lot, the pixels themselves are what one wants to see.
    let method = match size.0 as f32 / width as f32 {
        2.0.. => ResizeAlg::Nearest,
        1.0.. => ResizeAlg::Convolution(FilterType::CatmullRom),
        _ => ResizeAlg::Convolution(FilterType::Lanczos3),
    };
    let options = ResizeOptions::new().resize_alg(method);
    Resizer::new().resize(&from, &mut to, &options).map_err(|e| e.to_string())?;
    Ok(finish(to.into_vec(), size.0, false))
}

/// A drawing is drawn anew for each size, so it is always sharp.
pub fn drawing(tree: &Tree, (width, height): (u32, u32)) -> Result<Vec<u8>> {
    let mut pixels = Pixmap::new(width, height).ok_or("it is too large")?;
    let scale =
        Transform::from_scale(width as f32 / tree.size().width(), height as f32 / tree.size().height());
    resvg::render(tree, scale, &mut pixels.as_mut());
    Ok(finish(pixels.take(), width, true))
}

/// Puts light squares behind transparent parts, and turns red, green and blue around. `multiplied` says
/// that the colors were already multiplied with the opacity.
fn finish(mut pixels: Vec<u8>, width: u32, multiplied: bool) -> Vec<u8> {
    let (all, _) = pixels.as_chunks_mut::<4>();
    for (index, pixel) in all.iter_mut().enumerate() {
        let [red, green, blue, opacity] = *pixel;
        *pixel = if opacity == 255 {
            [blue, green, red, 255]
        } else {
            let (x, y) = (index % width as usize, index / width as usize);
            let behind = if (x / SQUARE + y / SQUARE).is_multiple_of(2) { 255 } else { 216 };
            let part = |color: u8| {
                let own = if multiplied { color as u32 * 255 } else { color as u32 * opacity as u32 };
                ((own + behind * (255 - opacity as u32) + 127) / 255).min(255) as u8
            };
            [part(blue), part(green), part(red), 255]
        };
    }
    pixels
}
