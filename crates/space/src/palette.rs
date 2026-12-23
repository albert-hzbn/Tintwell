//! Colors for numbers.

use crate::Color;

/// Colors for numbers from 0 to 1.
pub type Palette = [Color; 256];

/// Their names, and some of their colors with the same distance between them. The first is as easy to read
/// for people who see fewer colors.
pub const PALETTES: [(&str, &[u32]); 5] = [
    (
        "Viridis",
        &[0x440154, 0x482878, 0x3e4989, 0x31688e, 0x26828e, 0x1f9e89, 0x35b779, 0x6ece58, 0xb5de2b, 0xfde725],
    ),
    ("Blue to red", &[0x3b4cc0, 0x6788ee, 0x9abbff, 0xc9d7f0, 0xedd1c2, 0xf7a889, 0xe26952, 0xb40426]),
    ("Rainbow", &[0x00007f, 0x0000ff, 0x007fff, 0x00ffff, 0x7fff7f, 0xffff00, 0xff7f00, 0xff0000, 0x7f0000]),
    (
        "Inferno",
        &[0x000004, 0x1b0c41, 0x4a0c6b, 0x781c6d, 0xa52c60, 0xcf4446, 0xed6925, 0xfb9b06, 0xf7d13d, 0xfcffa4],
    ),
    ("Gray", &[0x181818, 0xf4f4f4]),
];

/// The colors of one of `PALETTES`.
pub fn palette(index: usize) -> Palette {
    let stops = PALETTES[index.min(PALETTES.len() - 1)].1;
    std::array::from_fn(|i| {
        let at = i as f32 / 255. * (stops.len() - 1) as f32;
        let from = (at as usize).min(stops.len() - 2);
        let part = at - from as f32;
        let [a, b] = [stops[from], stops[from + 1]].map(u32::to_be_bytes);
        std::array::from_fn(|c| (a[c + 1] as f32 * (1. - part) + b[c + 1] as f32 * part).round() as u8)
    })
}
