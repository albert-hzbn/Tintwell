//! How exact, slow and large a calculation gets, compared with the suggested one.

use calculation::{crystal::Kind, effort};
use extension::form::Meter;

use crate::settings::Setup;

pub(super) fn meters(setup: &Setup) -> Vec<Meter> {
    let usual = setup.usual();
    let waves = setup.cutoff() / usual.cutoff();
    let points = match (setup.spacing(), usual.spacing()) {
        (Some(now), Some(usual)) => (usual / now).powf(0.6),
        _ => 1.,
    };
    let limit = setup.number("EDIFF", 1e-4).abs().max(1e-12).log10() / usual.number("EDIFF", 1e-5).log10();
    effort::meters(&[waves, points, limit], setup.work(), usual.work())
}

/// About how large WAVECAR and CHGCAR get, in MB.
pub(super) fn sizes(setup: &Setup) -> [f64; 2] {
    let of = |kind: &Kind| {
        let known = setup.potentials.iter().find(|p| p.symbol == kind.symbol).map(|p| p.electrons);
        kind.count as f64 * known.unwrap_or(8.)
    };
    let electrons: f64 = setup.crystal.kinds.iter().map(of).sum();
    effort::sizes(&setup.crystal, setup.work(), electrons, 18.)
}
