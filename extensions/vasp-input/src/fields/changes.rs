//! What a change in the form does to the files.

use calculation::{
    points::Points,
    task::{QUALITIES, Quality},
};

use crate::settings::{ALL, Setup, moments};

/// Changes a field. An empty value takes the setting out.
pub fn apply(setup: &mut Setup, id: &str, value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.contains(['\n', '#', '!', ';', '=']) {
        return Err("Only the value itself".into());
    }
    let count = |most: usize| -> Result<usize, String> {
        let count = value.parse::<f64>().map_err(|_| "This has to be a number".to_owned())?;
        if !(1. ..=most as f64).contains(&count) {
            return Err(format!("From 1 to {most}"));
        }
        Ok(count.round() as usize)
    };
    let number = || -> Result<f64, String> {
        let number = value.replace(['d', 'D'], "e").parse::<f64>().ok().filter(|v| v.is_finite());
        number.ok_or_else(|| "This has to be a number".to_owned())
    };
    match id {
        "task" => {
            let task = ALL.iter().find(|(_, id, _)| *id == value).ok_or("There is no such task")?;
            setup.set_task(task.0);
        }
        "quality" => {
            if let Some((quality, ..)) = QUALITIES.iter().find(|(_, id, _)| *id == value) {
                setup.set_quality(*quality);
            }
        }
        "spacing" => {
            let spacing = number()?;
            if !(0.02..=5.).contains(&spacing) {
                return Err("From 0.02 to 5".into());
            }
            let grid = setup.crystal.grid(spacing);
            if let Points::Grid { counts, .. } = &mut setup.points {
                *counts = grid;
            }
            setup.has_points = true;
        }
        "k1" | "k2" | "k3" => {
            let (axis, count) = (id.as_bytes()[1] - b'1', count(100)?);
            if let Points::Grid { counts, .. } = &mut setup.points {
                counts[axis as usize] = count;
            }
            setup.has_points = true;
        }
        "center" => {
            if let Points::Grid { has_gamma, .. } = &mut setup.points {
                *has_gamma = value == "gamma";
            }
            setup.has_points = true;
        }
        "line" => {
            setup.points = Points::Lines { count: count(1000)? };
            setup.has_points = true;
        }
        "own-points" => {
            if value == "grid" {
                let task = setup.task();
                setup.points = setup.even_grid(task, Quality::Normal);
                setup.has_points = true;
            }
        }
        "ISPIN" => setup.set_spins(value == "on"),
        "order" => {
            if value != "own" {
                setup.set_moments(value == "alternate");
            }
        }
        "functional" => {
            if value != "other" {
                setup.set_functional(value);
            }
        }
        "LDAU" => setup.set_hubbard((value == "on").then_some(4.)),
        _ if id.starts_with("U-") => {
            let energy = if value.is_empty() { 0. } else { number()? };
            if !(0. ..=20.).contains(&energy) {
                return Err("From 0 to 20".into());
            }
            setup.set_hubbard_of(id[2..].parse().unwrap_or(usize::MAX), energy);
        }
        "LSORBIT" => setup.set_orbit(value == "on"),
        "mixing" => setup.set_mixing(value),
        "dipole" => setup.set_dipole(value == "on"),
        "charge" => {
            let charge = if value.is_empty() { 0. } else { number()? };
            if setup.electrons().is_none_or(|all| charge.abs() >= all || charge.abs() > 100.) {
                return Err("More than there are electrons".into());
            }
            setup.set_charge(charge);
        }
        "thermostat" => setup.set_thermostat(value),
        "elastic" => {
            setup.set("ISIF", if value == "on" { "3" } else { "2" });
        }
        "LORBIT" => setup.set("LORBIT", if value == "on" { "11" } else { "0" }),
        "LWAVE" | "LCHARG" | "LVHAR" | "LAECHG" => {
            setup.set(id, if value == "on" { ".TRUE." } else { ".FALSE." })
        }
        "MAGMOM" if !value.is_empty() => {
            if moments(value).is_none() {
                return Err("Only numbers such as 5 or 4*0.6".into());
            }
            setup.set(id, value);
        }
        "TEBEG" if !value.is_empty() => {
            if number()? < 0. {
                return Err("It cannot be colder than 0 K".into());
            }
            // Both ends, or it would heat up or cool down, unless that is wanted.
            let (start, end) = (setup.incar.number("TEBEG"), setup.incar.number("TEEND"));
            setup.set("TEBEG", value);
            if end.is_none() || start == end {
                setup.set("TEEND", value);
            }
        }
        "TEEND" | "PSTRESS" if !value.is_empty() => {
            if number()? < 0. && id == "TEEND" {
                return Err("It cannot be colder than 0 K".into());
            }
            setup.set(id, value);
        }
        "ENCUT" | "EDIFF" | "SIGMA" | "POTIM" | "EDIFFG" | "CSHIFT" if !value.is_empty() => {
            let number = number()?;
            if id != "EDIFFG" && number <= 0. {
                return Err("This has to be more than 0".into());
            }
            setup.set(id, value);
        }
        "NELM" | "KPAR" | "NCORE" | "NEDOS" | "NBANDS" if !value.is_empty() => {
            let count = count(1_000_000)?;
            setup.set(id, count.to_string());
        }
        "NSW" if !value.is_empty() => {
            let steps = number()?;
            if !(0. ..=1e7).contains(&steps) {
                return Err("0 or more".into());
            }
            setup.set(id, (steps.round() as i64).to_string());
        }
        _ if value.is_empty() => setup.incar.remove(id),
        _ => setup.set(id, value),
    }
    Ok(())
}
