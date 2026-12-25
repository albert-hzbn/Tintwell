//! What is wrong or risky, for one setting and for all together.

use calculation::{controls::written, crystal::Lattice, points::Points, task::Task};
use extension::form::Note;

use super::{algorithm, is_near};
use crate::settings::{Setup, moments};

/// What is wrong or risky about a setting.
pub(super) fn problem(setup: &Setup, id: &str) -> Option<String> {
    let task = setup.task();
    let is_metal = setup.crystal.is_metal();
    let is_grid = matches!(setup.points, Points::Grid { .. });
    let few = setup.points.total(&setup.crystal) < 4;
    let smearing = setup.number("ISMEAR", 1.) as i32;
    let text = match id {
        "structure" => "VASP needs a POSCAR. Choose the file to make it from".into(),
        "ENCUT" => match setup.needed_cutoff() {
            Some(needed) if setup.cutoff() < needed - 0.5 => {
                format!("POTCAR asks for at least {needed:.0} eV")
            }
            Some(needed) if task == Task::Cell && setup.cutoff() < needed * 1.29 => {
                format!("A cell that changes needs about {:.0} eV", (needed * 0.13).ceil() * 10.)
            }
            None if setup.cutoff() < 300. => "Too low for most elements".into(),
            None if task == Task::Cell && setup.cutoff() < 500. => {
                "A cell that changes needs more, about 520 eV".into()
            }
            _ => return None,
        },
        "EDIFF" if setup.number("EDIFF", 1e-4) > 1.1e-4 => "Forces and energies will be rough".into(),
        "ISMEAR" if smearing == -5 && few && is_grid => "Tetrahedra need at least 4 k-points".into(),
        "ISMEAR" if smearing == -5 && !is_grid => "Tetrahedra need an even grid, not lines".into(),
        "ISMEAR" if smearing == -5 && is_metal && setup.moves() => {
            "Forces in metals are wrong with tetrahedra. Use Methfessel-Paxton".into()
        }
        "ISMEAR" if smearing > 0 && !is_metal && !setup.crystal.is_example => {
            "Only right for metals. If this has a gap, use Gaussian".into()
        }
        "SIGMA" if smearing >= 0 && setup.number("SIGMA", 0.2) > if smearing > 0 { 0.25 } else { 0.11 } => {
            "So wide a smearing changes the energies".into()
        }
        "ISPIN" if !setup.has_spins() && setup.crystal.may_be_magnetic() && !setup.crystal.is_example => {
            "This has elements that are often magnetic".into()
        }
        "MAGMOM" => {
            let text = setup.incar.get("MAGMOM").filter(|text| !text.ends_with('\\'))?;
            match moments(text) {
                None => "Only numbers such as 5 or 4*0.6".into(),
                Some(all) if !setup.crystal.is_example && all.len() != setup.crystal.atoms() => {
                    format!("{} moments for {} atoms", all.len(), setup.crystal.atoms())
                }
                _ => return None,
            }
        }
        "center" => match setup.points {
            Points::Grid { has_gamma: false, .. }
                if matches!(setup.crystal.lattice(), Lattice::Hexagonal | Lattice::FaceCentered) =>
            {
                "This lattice needs its grid at Γ, or its symmetry gets lost".into()
            }
            _ => return None,
        },
        "ALGO" if setup.functional() == "hse" && algorithm(setup).contains("Fast") => {
            "HSE06 does not work with this. Use All or Damped".into()
        }
        "functional" if task == Task::Bands && matches!(setup.functional(), "hse" | "r2scan") => {
            "Bands from a kept density only work with PBE and PBEsol".into()
        }
        "LREAL" if is_near(setup) == Some(true) && setup.crystal.atoms() < 10 => {
            "Not exact, and no faster for so few atoms".into()
        }
        "IBRION" if setup.way() == 0 => return None,
        "POTIM" if task == Task::Heat && setup.number("POTIM", 0.5) > 3. => {
            "Atoms move too far in so long a step".into()
        }
        "EDIFFG" if setup.number("EDIFFG", 0.) > 0. => {
            "Positive: it looks at the energy, not at the forces".into()
        }
        "LCHARG" if task == Task::Energy && setup.incar.is_on("LCHARG") == Some(false) => {
            "Bands cannot follow without CHGCAR".into()
        }
        _ => return None,
    };
    Some(text)
}

/// A value that solves the problem of a setting. The usual values solve most others.
pub(super) fn fix(setup: &Setup, id: &str) -> Option<String> {
    let value = match id {
        "structure" if setup.found.len() == 1 => &setup.found[0],
        "ISPIN" | "LCHARG" => "on",
        "MAGMOM" => {
            let mut other = setup.clone();
            other.set_moments(false);
            return other.incar.get("MAGMOM").map(str::to_owned);
        }
        "center" => "gamma",
        "ALGO" if setup.crystal.is_metal() => "Damped",
        "ALGO" => "All",
        "functional" => "pbe",
        "LREAL" => ".FALSE.",
        "SIGMA" => return Some(written(if setup.number("ISMEAR", 1.) > 0. { 0.2 } else { 0.05 })),
        "ISMEAR" if setup.crystal.is_metal() && setup.moves() => "1",
        "ISMEAR" => "0",
        "EDIFFG" => "-0.02",
        "POTIM" => "2",
        _ => return None,
    };
    Some(value.into())
}

/// What else has to be there, in the order in which it matters.
pub(super) fn notes(setup: &Setup) -> Vec<Note> {
    let mut notes = vec![];
    let mut add = |is_problem: bool, text: String| notes.push(Note { text, is_problem });
    if setup.crystal.is_example {
        // Otherwise the field for the structure says it.
        if setup.found.is_empty() {
            add(
                true,
                "There is no POSCAR in this folder. Put one here, or a CIF file to make it from. Until then, \
                 all suggestions are for silicon."
                    .into(),
            );
        }
    } else {
        let mut wanted: Vec<_> = setup.crystal.kinds.iter().map(|kind| kind.symbol.as_str()).collect();
        wanted.dedup();
        let there: Vec<_> = setup.potentials.iter().map(|p| p.symbol.as_str()).collect();
        let list = wanted.join(", ");
        if there.is_empty() {
            add(
                true,
                format!(
                    "VASP also needs a POTCAR, which only comes with its license. Join the ones for {list}, in this order."
                ),
            );
        } else if there != wanted {
            add(
                true,
                format!(
                    "POTCAR has {}, but POSCAR has {list}. They must be the same, in the same order.",
                    there.join(", ")
                ),
            );
        }
    }
    if setup.task() == Task::Bands {
        add(false, "Copy the CHGCAR of an energy calculation into this folder before you start.".into());
    }
    if setup.task() == Task::Cell && (0..3).any(|axis| setup.crystal.is_empty_along(axis)) {
        add(true, "There is empty space in this cell, which will shrink. Relax only the atoms.".into());
    }
    if setup.incar.get("KSPACING").is_some() && setup.has_points {
        add(false, "KSPACING does nothing, as there is a KPOINTS file.".into());
    }
    notes
}
