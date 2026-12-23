//! Turns a picture of a video into the colors and size that the editor wants.

use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
};

use crate::{container::Result, source::Picture};

/// A picture in another size and turned right by 90 degrees so many times, as the editor wants the pixels.
pub fn picture(picture: &Picture, turns: usize, (width, height): (u32, u32)) -> Result<Vec<u8>> {
    let lying = turns % 2 == 1;
    let size = if lying { (height, width) } else { (width, height) };
    let half = |length: usize, by: u32| length.div_ceil(1 << by);
    let colors = (half(picture.width, picture.shared.0), half(picture.height, picture.shared.1));
    // Before the colors are mixed, there are fewer numbers to work on.
    let light = resize(&picture.planes[0], picture.strides[0], (picture.width, picture.height), size)?;
    let blue = resize(&picture.planes[1], picture.strides[1], colors, size)?;
    let red = resize(&picture.planes[2], picture.strides[2], colors, size)?;
    // Large videos use other colors than the small ones of the past. In 1/65536.
    let [red_red, green_blue, green_red, blue_blue] = if picture.height.max(picture.width) >= 1280 {
        [117_489, 13_975, 34_925, 138_438]
    } else {
        [104_597, 25_675, 53_279, 132_201]
    };
    let mut pixels = vec![255; light.len() * 4];
    let (all, _) = pixels.as_chunks_mut::<4>();
    for (((pixel, light), blue), red) in all.iter_mut().zip(&light).zip(&blue).zip(&red) {
        let light = (*light as i32 - 16) * 76_309 + 32_768;
        let (blue, red) = (*blue as i32 - 128, *red as i32 - 128);
        let part = |value: i32| (value >> 16).clamp(0, 255) as u8;
        pixel[0] = part(light + blue_blue * blue);
        pixel[1] = part(light - green_blue * blue - green_red * red);
        pixel[2] = part(light + red_red * red);
    }
    Ok(turn(pixels, size, turns))
}

fn resize(plane: &[u8], stride: usize, from: (usize, usize), to: (u32, u32)) -> Result<Vec<u8>> {
    let tight;
    let plane = if stride == from.0 {
        plane.get(..from.0 * from.1).ok_or("the picture is damaged")?
    } else {
        tight = plane
            .chunks(stride.max(1))
            .take(from.1)
            .flat_map(|row| row.iter().take(from.0))
            .copied()
            .collect::<Vec<_>>();
        &tight
    };
    if (from.0 as u32, from.1 as u32) == to {
        return Ok(plane.to_vec());
    }
    let from =
        ImageRef::new(from.0 as u32, from.1 as u32, plane, PixelType::U8).map_err(|e| e.to_string())?;
    let mut result = Image::new(to.0, to.1, PixelType::U8);
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
    Resizer::new().resize(&from, &mut result, &options).map_err(|e| e.to_string())?;
    Ok(result.into_vec())
}

fn turn(pixels: Vec<u8>, (width, height): (u32, u32), turns: usize) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let (all, _) = pixels.as_chunks::<4>();
    match turns % 4 {
        0 => pixels,
        2 => all.iter().rev().flatten().copied().collect(),
        turns => {
            // Goes through the columns of the picture as it lies.
            let column = |x: usize| (0..height).map(move |y| (x, y));
            let place = |(x, y): (usize, usize)| {
                let (x, y) = if turns == 1 { (x, height - 1 - y) } else { (width - 1 - x, y) };
                all[y * width + x]
            };
            (0..width).flat_map(column).flat_map(place).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning() {
        // One row with the pixels 1, 2 and 3 over another with 4, 5 and 6.
        let pixels: Vec<u8> = (1..=6).flat_map(|n| [n; 4]).collect();
        let turned = |turns| turn(pixels.clone(), (3, 2), turns).chunks(4).map(|p| p[0]).collect::<Vec<_>>();
        assert_eq!(turned(0), [1, 2, 3, 4, 5, 6]);
        assert_eq!(turned(1), [4, 1, 5, 2, 6, 3]);
        assert_eq!(turned(2), [6, 5, 4, 3, 2, 1]);
        assert_eq!(turned(3), [3, 6, 2, 5, 1, 4]);
    }

    #[test]
    fn colors() {
        let plain = |light, blue, red| Picture {
            width: 4,
            height: 2,
            planes: [vec![light; 8], vec![blue; 2], vec![red; 2]],
            strides: [4, 2, 2],
            shared: (1, 1),
            at: 0.,
        };
        let first = |light, blue, red| picture(&plain(light, blue, red), 0, (4, 2)).unwrap()[..4].to_vec();
        assert_eq!(first(16, 128, 128), [0, 0, 0, 255]);
        assert_eq!(first(235, 128, 128), [255, 255, 255, 255]);
        let red = first(81, 90, 240);
        assert!(red[0] < 3 && red[1] < 3 && red[2] > 252, "{red:?}");
        assert_eq!(picture(&plain(16, 128, 128), 1, (6, 9)).unwrap().len(), 6 * 9 * 4);
    }
}
