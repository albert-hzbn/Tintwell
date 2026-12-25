//! How exact, slow and large a calculation gets, compared with the suggested one.

use calculation::{effort, task::Quality};
use extension::form::Meter;

use crate::settings::Setup;

pub(super) fn meters(setup: &Setup) -> Vec<Meter> {
    let usual = setup.usual(Quality::Normal);
    let waves = setup.cutoff() / usual.cutoff();
    let density = setup.density_cutoff() / setup.needed_density().max(1.);
    let points = match (setup.spacing(), usual.spacing()) {
        (Some(now), Some(usual)) => (usual / now).powf(0.6),
        _ => 1.,
    };
    let limit = |setup: &Setup| setup.number("conv_thr", 1e-6).abs().clamp(1e-20, 0.1).log10();
    let parts = [waves, density.max(waves.min(1.)), points, limit(setup) / limit(&usual)];
    effort::meters(&parts, setup.work(), usual.work())
}

/// About how large the orbitals and the density get, in MB.
pub(super) fn sizes(setup: &Setup) -> [f64; 2] {
    let electrons = setup.electrons().unwrap_or(8. * setup.crystal.atoms() as f64);
    effort::sizes(&setup.crystal, setup.work(), electrons, 16.)
}
