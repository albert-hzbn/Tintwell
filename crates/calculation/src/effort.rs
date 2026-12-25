//! How exact, slow and large a calculation gets, compared with the suggested one. All of it is a rough guess.

use std::f64::consts::{PI, TAU};

use extension::form::{Ink, Meter};

use crate::crystal::Crystal;

/// What decides how long a calculation takes.
#[derive(Clone, Copy, Debug)]
pub struct Work {
    /// The cutoff of the waves, in eV.
    pub cutoff: f64,
    pub has_spins: bool,
    /// The k-points that are really worked out.
    pub points: usize,
    /// When the electrons are done, in eV.
    pub limit: f64,
    /// The most steps for the electrons.
    pub most_rounds: f64,
    /// How much longer the functional takes than PBE.
    pub functional: f64,
    /// How often the atoms move.
    pub steps: f64,
}

impl Work {
    /// Time and memory, compared with nothing in particular.
    pub fn effort(&self) -> (f64, f64) {
        let spins = if self.has_spins { 2. } else { 1. };
        let memory = self.cutoff.powf(1.5) * spins * self.points as f64;
        let limit = self.limit.abs().clamp(1e-12, 0.1);
        let rounds = (4. - limit.log10() * 2.).min(self.most_rounds.max(1.));
        (memory * rounds * self.functional * self.steps, memory)
    }
}

/// About how many steps the atoms need until the forces are this small, in eV/Å.
pub fn steps_to_relax(force: f64, most: f64) -> f64 {
    (6. - 6. * force.abs().clamp(1e-4, 1.).log10()).min(most).max(1.)
}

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

/// Accuracy, time and memory. `parts` says how near each limit is to the suggested one, which is 1. The worst
/// counts, as errors add up.
pub fn meters(parts: &[f64], now: Work, usual: Work) -> Vec<Meter> {
    let ((time, memory), (usual_time, usual_memory)) = (now.effort(), usual.effort());
    let meter = |name: &str, times: f64| {
        let (label, color) = compared(times);
        let part = (0.5 + times.max(1e-9).log10() / 4.).clamp(0.03, 1.) as f32;
        Meter { name: name.into(), part, label, color }
    };
    let worst = parts.iter().copied().fold(f64::MAX, f64::min);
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

/// About how large the files with the orbitals and with the density get, in MB. The density is written as text
/// by VASP, with eighteen letters for each point of the grid, and in eight bytes by others.
pub fn sizes(crystal: &Crystal, work: Work, electrons: f64, bytes_for_density: f64) -> [f64; 2] {
    let volume = crystal.volume();
    let reach = (work.cutoff / 3.81).sqrt();
    let waves = volume * reach.powi(3) / (6. * PI.powi(2));
    let bands = electrons / 2. + crystal.atoms() as f64 / 2.;
    let spins = if work.has_spins { 2. } else { 1. };
    // Eight bytes for each wave.
    let orbitals = waves * bands * work.points as f64 * spins * 8. / 1e6;
    let fine = volume * (4. * reach / TAU).powi(3);
    [orbitals, fine * bytes_for_density * spins / 1e6]
}
