//! Element symbols, names, covalent radii, masses and colours (the C++
//! util/ElementData and util/ElementColourSchemes).

use super::element_tables as t;

/// The chemical symbol for atomic number z (1-118), or "?".
pub fn symbol(z: i32) -> &'static str {
    if (1..=118).contains(&z) { t::SYMBOLS[z as usize] } else { "?" }
}

/// Atomic number of a symbol (exact case, as the C++ lookups), or 0.
pub fn atomic_number(symbol: &str) -> i32 {
    (1..=118).find(|&z| t::SYMBOLS[z as usize] == symbol).map_or(0, |z| z as i32)
}

/// Covalent radius of z (1.6 outside the table, as the C++ default).
pub fn covalent_radius(z: i32) -> f32 {
    if (0..=118).contains(&z) { t::COVALENT_RADII[z as usize] } else { 1.6 }
}

/// Standard atomic weight of z; 1.0 out of range.
pub fn atomic_mass(z: i32) -> f64 {
    if (1..=118).contains(&z) { t::MASSES[z as usize] } else { 1.0 }
}

/// Default (CPK-style) colour; z is clamped to 1-118.
pub fn default_colour(z: i32) -> [f32; 3] {
    t::DEFAULT_COLOURS[z.clamp(1, 118) as usize]
}
