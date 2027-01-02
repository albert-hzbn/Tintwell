//! What a change in the form does to the input.

use calculation::{
    points::Points,
    task::{QUALITIES, Quality, TASKS},
};

use super::index_of;
use crate::{atoms, settings::Setup};

/// Changes a field. An empty value takes the setting out.
pub fn apply(setup: &mut Setup, id: &str, value: &str) -> Result<(), String> {
    let value = value.trim();
    // It would end the text or the setting.
    if value.contains(['\n', '\r', '\'', '"', '!']) {
        return Err("Only the value itself, without quotes".into());
    }
    let number = |from: f64, to: f64| -> Result<f64, String> {
        let number = value.replace(['d', 'D'], "e").parse::<f64>().ok().filter(|v| v.is_finite());
        let number = number.ok_or_else(|| "This has to be a number".to_owned())?;
        match (from..=to).contains(&number) {
            true => Ok(number),
            false => Err(format!("From {from} to {to}")),
        }
    };
    let positive = || -> Result<(), String> {
        let is_positive = number(f64::MIN, f64::MAX)? > 0.;
        is_positive.then_some(()).ok_or_else(|| "This has to be more than 0".into())
    };
    if let Some(index) = index_of(id, "file-") {
        let mut all = setup.species.clone();
        let one = all.get_mut(index).ok_or("There is no such kind of atom")?;
        if value.is_empty() || value.contains(char::is_whitespace) {
            return Err("The name of a file, without spaces".into());
        }
        one.file = value.into();
        atoms::write_species(&mut setup.input, &all);
        return Ok(());
    }
    if let Some(index) = index_of(id, "start-") {
        let key = format!("starting_magnetization({})", index + 1);
        match value.is_empty() {
            true => setup.input.remove(&key),
            false => {
                number(-1., 1.)?;
                setup.set(&key, value);
            }
        }
        return Ok(());
    }
    if let Some(index) = index_of(id, "hubbard-") {
        let energy = if value.is_empty() { 0. } else { number(0., 20.)? };
        setup.set_hubbard(index, energy);
        return Ok(());
    }
    match id {
        "task" => {
            let task = TASKS.iter().find(|(_, id, _)| *id == value).ok_or("There is no such task")?;
            setup.set_task(task.0);
        }
        "quality" => {
            if let Some((quality, ..)) = QUALITIES.iter().find(|(_, id, _)| *id == value) {
                setup.set_quality(*quality);
            }
        }
        "spacing" => {
            let counts = setup.crystal.grid(number(0.02, 5.)?);
            if let Points::Grid { has_gamma, shift, .. } = setup.points() {
                setup.set_points(&Points::Grid { has_gamma, counts, shift });
            }
        }
        "k1" | "k2" | "k3" => {
            let count = number(1., 100.)?.round() as usize;
            if let Points::Grid { has_gamma, mut counts, shift } = setup.points() {
                counts[(id.as_bytes()[1] - b'1') as usize] = count;
                setup.set_points(&Points::Grid { has_gamma, counts, shift });
            }
        }
        "shift" => {
            if let (Points::Grid { has_gamma, counts, .. }, Some(shift)) =
                (setup.points(), [("none", 0.), ("half", 0.5)].iter().find(|(id, _)| *id == value))
            {
                setup.set_points(&Points::Grid { has_gamma, counts, shift: [shift.1; 3] });
            }
        }
        "line" => setup.set_points(&Points::Lines { count: number(1., 1000.)?.round() as usize }),
        "own-points" => {
            if value == "grid" {
                let grid = setup.even_grid(setup.task(), Quality::Normal);
                setup.set_points(&grid);
            }
        }
        "nspin" => setup.set_spins(value == "on"),
        "order" => {
            // The same one again would only change how it is written.
            if value != "own" && setup.order() != Some(value) {
                setup.set_order(value == "alternate")?;
            }
        }
        "lspinorb" => setup.set_orbit(value == "on"),
        "mixing" => setup.set_mixing(value),
        "dipole" => setup.set_dipole(value == "on"),
        "tot_charge" => match if value.is_empty() { 0. } else { number(-100., 100.)? } {
            0. => setup.input.remove(id),
            charge if setup.electrons().is_some_and(|all| all + setup.number(id, 0.) <= charge) => {
                return Err("More than there are electrons".into());
            }
            _ => setup.set(id, value),
        },
        "hours" => match if value.is_empty() { 0. } else { number(0., 10_000.)? } {
            0. => setup.input.remove("max_seconds"),
            hours => setup.set("max_seconds", ((hours * 3600.).round() as i64).to_string()),
        },
        "tprnfor" | "tstress" => setup.set(id, if value == "on" { ".true." } else { ".false." }),
        // pw.x wants these letters.
        "mixing_mode" if value == "tf" => setup.set(id, "TF"),
        "mixing_mode" if value == "local-tf" => setup.set(id, "local-TF"),
        "filling" => setup.set_filling(value),
        "functional" => match value {
            "files" | "" => setup.input.remove("input_dft"),
            _ => setup.set("input_dft", value),
        },
        "vdw" => match value {
            "d3" | "d3bj" => {
                setup.set("vdw_corr", "dft-d3");
                setup.set("dftd3_version", if value == "d3" { "3" } else { "4" });
            }
            "none" | "" => {
                setup.input.remove("vdw_corr");
                setup.input.remove("dftd3_version");
            }
            // It is one that was there before.
            _ if value.starts_with("d3,") => {}
            _ => setup.set("vdw_corr", value),
        },
        "assume_isolated" => match value {
            "2d" => setup.set(id, "2D"),
            "none" | "" => setup.input.remove(id),
            _ => setup.set(id, value),
        },
        // pw.x wants these letters.
        "cell_dofree" if value == "2dxy" => setup.set(id, "2Dxy"),
        _ if value.is_empty() => setup.input.remove(id),
        "ecutwfc" | "ecutrho" | "conv_thr" | "degauss" | "dt" | "forc_conv_thr" | "etot_conv_thr" => {
            positive()?;
            setup.set(id, value);
        }
        "mixing_beta" => {
            positive()?;
            number(0., 1.)?;
            setup.set(id, value);
        }
        "electron_maxstep" | "nbnd" => setup.set(id, (number(1., 1e6)?.round() as i64).to_string()),
        "nstep" => setup.set(id, (number(0., 1e7)?.round() as i64).to_string()),
        "tempw" => {
            number(0., 1e6)?;
            setup.set(id, value);
        }
        "press" => {
            number(-1e5, 1e5)?;
            setup.set(id, value);
        }
        _ => setup.set(id, value),
    }
    Ok(())
}
