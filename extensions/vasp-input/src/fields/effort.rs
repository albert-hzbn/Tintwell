//! How exact, slow and large a calculation gets, compared with the suggested one.

use extension::form::{Ink, Meter};

use crate::settings::Setup;

/// The same as a word when it is not much different.
fn compared(times: f64) -> (String, Ink) {
    let text = match times {
        t if t > 1e4 => "more than 10,000 ×".to_owned(),
        t if t >= 10. => format!("{t:.0} × the suggested"),
        t if t > 1.15 => format!("{t:.1} × the suggested"),
        t if t > 0.87 => "as suggested".to_owned(),
        t if t > 0.01 => format!("{:.0} % of the suggested", t * 100.),
        _ => "nearly none".to_owned(),
    };
    let ink = match times {
        t if t > 8. => Ink::Bad,
        t if t > 2. => Ink::Careful,
        _ => Ink::Good,
    };
    (text, ink)
}

pub(super) fn meters(setup: &Setup) -> Vec<Meter> {
    let usual = setup.usual();
    let ((time, memory), (usual_time, usual_memory)) = (setup.effort(), usual.effort());
    let meter = |name: &str, times: f64| {
        let (label, color) = compared(times);
        let part = (0.5 + times.max(1e-9).log10() / 4.).clamp(0.03, 1.) as f32;
        Meter { name: name.into(), part, label, color }
    };
    // How near each of the limits is to the suggested one. The worst counts, as errors add up.
    let waves = setup.cutoff() / usual.cutoff();
    let points = match (setup.spacing(), usual.spacing()) {
        (Some(now), Some(usual)) => usual / now,
        _ => 1.,
    };
    let limit = setup.number("EDIFF", 1e-4).abs().max(1e-12).log10() / usual.number("EDIFF", 1e-5).log10();
    let worst = waves.min(points.powf(0.6)).min(limit);
    let (label, color) = match worst {
        w if w > 1.08 => ("better than most need", Ink::Good),
        w if w > 0.93 => ("good for most work", Ink::Good),
        w if w > 0.75 => ("for tests", Ink::Careful),
        _ => ("not to be trusted", Ink::Bad),
    };
    let accuracy = Meter {
        name: "Accuracy".into(),
        part: ((worst - 0.45) / 0.8).clamp(0.05, 1.) as f32,
        label: label.into(),
        color,
    };
    vec![accuracy, meter("Time", time / usual_time), meter("Memory", memory / usual_memory)]
}

/// About how large WAVECAR and CHGCAR get, in MB.
pub(super) fn sizes(setup: &Setup) -> (f64, f64) {
    let volume = setup.crystal.volume();
    let reach = (setup.cutoff() / 3.81).sqrt();
    let waves = volume * reach.powi(3) / (6. * std::f64::consts::PI.powi(2));
    let of = |kind: &crate::crystal::Kind| {
        let known = setup.potentials.iter().find(|p| p.symbol == kind.symbol).map(|p| p.electrons);
        kind.count as f64 * known.unwrap_or(8.)
    };
    let electrons: f64 = setup.crystal.kinds.iter().map(of).sum();
    let bands = electrons / 2. + setup.crystal.atoms() as f64 / 2.;
    let spins = if setup.has_spins() { 2. } else { 1. };
    let points = setup.points.worked_out(&setup.crystal) as f64;
    // Eight bytes for each wave, and eighteen letters for each point of the fine grid.
    let fine = volume * (4. * reach / std::f64::consts::TAU).powi(3);
    (waves * bands * points * spins * 8. / 1e6, fine * 18. * spins / 1e6)
}
