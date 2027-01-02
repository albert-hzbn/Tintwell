//! What is wrong or risky, for one setting and for all together.

use calculation::{controls::written, crystal::Lattice, points::Points, task::Task};
use extension::form::Note;

use super::index_of;
use crate::{
    atoms,
    pseudo::Kind,
    settings::{Setup, TIME},
    shelf::Look,
};

/// The longest time step that is safe, in the unit of pw.x.
fn longest_step(setup: &Setup) -> f64 {
    let has_light = setup.crystal.kinds.iter().any(|kind| kind.number <= 2);
    if has_light { 25. } else { 60. }
}

fn is_odd(setup: &Setup) -> bool {
    setup.electrons().is_some_and(|count| (count - 2. * (count / 2.).round()).abs() > 0.5)
}

fn has_soft_files(setup: &Setup) -> bool {
    let mut known = setup.species.iter().filter_map(|one| one.look.known());
    known.any(|pseudo| pseudo.kind != Kind::NormConserving)
}

fn file_problem(setup: &Setup, index: usize) -> Option<String> {
    let one = setup.species.get(index)?;
    let has_none = setup.offered.get(index).is_none_or(Vec::is_empty);
    let pseudo = match &one.look {
        Look::Known(pseudo) => pseudo,
        Look::Unknown => return None,
        Look::Missing if has_none => {
            return Some(format!(
                "There is no pseudopotential for {} in this folder. Get one, such as from the SSSP library",
                one.element
            ));
        }
        Look::Missing => return Some("This file is not in the folder".into()),
    };
    if pseudo.element != one.element {
        return Some(format!("This file is for {}, not for {}", pseudo.element, one.element));
    }
    let wanted = setup.files_functional()?;
    if pseudo.functional != wanted {
        return Some(format!(
            "Made for {}, but others are for {wanted}. They must be the same",
            pseudo.functional
        ));
    }
    (pseudo.has_orbit && !setup.has_orbit()).then(|| "Made for spin-orbit coupling, which is off".into())
}

fn filling_problem(setup: &Setup) -> Option<String> {
    let (way, is_metal) = (setup.filling(), setup.crystal.is_metal());
    let points = setup.points();
    let text = match way.as_str() {
        "fixed" if is_metal => "Metals need smearing",
        "fixed" if is_odd(setup) => "An odd number of electrons needs smearing",
        "fixed" if setup.has_spins() && setup.input.get("tot_magnetization").is_none() => {
            "With spins, this needs smearing"
        }
        "mp" if !is_metal && !setup.crystal.is_example => {
            "Only right for metals. If this has a gap, use Gaussian"
        }
        _ if !way.starts_with("tetrahedra") => return None,
        _ if !matches!(points, Points::Grid { .. }) => "Tetrahedra need an even grid, not lines",
        _ if points.total(&setup.crystal) < 8 => "Tetrahedra need more k-points",
        "tetrahedra" if setup.moves() => "These tetrahedra give wrong forces",
        _ => return None,
    };
    Some(text.into())
}

/// What is wrong or risky about a setting.
pub(super) fn problem(setup: &Setup, id: &str) -> Option<String> {
    if let Some(index) = index_of(id, "file-") {
        return file_problem(setup, index);
    }
    if let Some(index) = index_of(id, "start-") {
        let all = setup.input.keys("starting_magnetization(");
        let is_none = all.iter().all(|key| setup.number(key, 0.) == 0.);
        let is_free = setup.input.get("tot_magnetization").is_none();
        // One field says it for all.
        let first = (0..setup.species.len()).find(|index| setup.usual_magnetization(*index).is_some());
        let is_it = is_none && is_free && first == Some(index);
        return is_it.then(|| "All start at 0, so there would be no magnetism".into());
    }
    let task = setup.task();
    let cutoff = setup.cutoff();
    let text = match id {
        "structure" => "This is still the example. Choose the file with your structure".into(),
        "pseudo_dir" => {
            let better = setup.better_folder.as_ref()?;
            format!("Some files are missing here. There are more in {better}")
        }
        "ecutwfc" => match setup.needed_cutoff() {
            Some(needed) if cutoff < needed - 0.5 => {
                format!("The pseudopotentials ask for at least {needed:.0} Ry")
            }
            None if cutoff < 25. => "Too low for most elements".into(),
            _ => return None,
        },
        "ecutrho" => match setup.density_cutoff() {
            density if density < 3.99 * cutoff => "It has to be at least 4 times the energy cutoff".into(),
            density if density < 0.75 * setup.needed_density() => {
                format!("These pseudopotentials need about {:.0} Ry", setup.needed_density())
            }
            _ => return None,
        },
        "conv_thr" if setup.number(id, 1e-6) > 1.1e-5 => "Forces and energies will be rough".into(),
        "mixing_beta" if setup.number(id, 0.7) > 0.8 => "So much often never gets to an end".into(),
        "filling" => return filling_problem(setup),
        "degauss" => {
            let most = if matches!(setup.filling().as_str(), "cold" | "mp") { 0.04 } else { 0.015 };
            match setup.number(id, 0.) {
                width if width <= 0. => "Smearing needs a width".into(),
                width if width > most => "So wide a smearing changes the energies".into(),
                _ => return None,
            }
        }
        "nbnd" => {
            let full = setup.full_bands()? as f64;
            let count = setup.input.number(id);
            let shows_empty = matches!(task, Task::Dos | Task::Bands);
            match count {
                Some(count) if count < full => format!("The electrons need at least {full}"),
                Some(count) if shows_empty && count < full + 2. => {
                    "Only the full bands: what is above the gap would be missing".into()
                }
                None if shows_empty => "Say how many, or empty bands may be missing".into(),
                _ => return None,
            }
        }
        "nspin" if !setup.has_spins() && setup.crystal.may_be_magnetic() && !setup.crystal.is_example => {
            "This has elements that are often magnetic".into()
        }
        "lspinorb" if setup.has_orbit() => {
            let has_hubbard = (0..setup.species.len()).any(|index| setup.hubbard(index) != 0.);
            let mut known = setup.species.iter().map(|one| one.look.known());
            if has_hubbard {
                "pw.x cannot do this with a Hubbard U".into()
            } else if !setup.species.is_empty() && known.all(|p| p.is_some_and(|pseudo| !pseudo.has_orbit)) {
                "No pseudopotential here is made for it. Get fully relativistic ones, often called “rel”"
                    .into()
            } else {
                return None;
            }
        }
        "dipole" if setup.has_dipole() => {
            if setup.word("assume_isolated") == "2d" {
                "Choose either this or “As a single layer”, not both".into()
            } else if task == Task::Cell {
                "pw.x has no pressure with this, so the cell cannot relax".into()
            } else if setup.crystal.across_layer().is_none() {
                "There is no empty space on both sides of a layer".into()
            } else {
                return None;
            }
        }
        "tot_charge"
            if setup.number(id, 0.) != 0.
                && setup.crystal.across_layer().is_some()
                && setup.word("assume_isolated") != "2d" =>
        {
            "Energies of a charged layer depend on the height of the cell".into()
        }
        "shift" => match setup.points() {
            Points::Grid { shift: [a, b, _], .. }
                if a + b > 0. && setup.crystal.lattice() == Lattice::Hexagonal =>
            {
                "This lattice needs its grid at Γ, or its symmetry gets lost".into()
            }
            _ => return None,
        },
        "functional" if matches!(task, Task::Dos | Task::Bands) && setup.functional() == "hse" => {
            "pw.x cannot do this step with HSE06".into()
        }
        "functional" if setup.moves() && setup.functional() == "hse" && has_soft_files(setup) => {
            "pw.x has no forces for HSE06 with these pseudopotentials, only with norm-conserving ones".into()
        }
        "functional" if setup.has_directions() && setup.functional() == "hse" && has_soft_files(setup) => {
            "pw.x cannot do HSE06 with spin-orbit coupling and these pseudopotentials".into()
        }
        "dt" if setup.number(id, 20.) > longest_step(setup) => {
            format!("Atoms move too far in {:.1} fs", setup.number(id, 20.) * TIME)
        }
        "cell_dofree" => {
            let now = setup.word(id);
            let is_all = matches!(now.as_str(), "" | "all" | "volume" | "shape");
            match setup.usual_freedom() {
                Some("all") => return None,
                Some(_) if is_all => "The empty space in this cell would shrink".into(),
                None => "There is empty space all around. Relax only the atoms".into(),
                _ => return None,
            }
        }
        "disk_io" if task == Task::Energy && matches!(setup.word(id).as_str(), "none" | "nowf") => {
            "Bands cannot follow if nothing is saved".into()
        }
        _ => return None,
    };
    Some(text)
}

/// A value that solves the problem of a setting. The usual values solve most others.
pub(super) fn fix(setup: &Setup, id: &str) -> Option<String> {
    if let Some(index) = index_of(id, "file-") {
        let wanted = setup.files_functional();
        let mut all = setup.offered.get(index)?.iter();
        let fits = |pseudo: &&crate::pseudo::Pseudo| {
            // Nothing is known about those on a host.
            pseudo.element.is_empty()
                || wanted.is_none_or(|wanted| pseudo.functional == wanted)
                    && pseudo.has_orbit == setup.has_orbit()
        };
        return all.find(fits).map(|pseudo| pseudo.file.clone());
    }
    if let Some(index) = index_of(id, "start-") {
        return setup.usual_magnetization(index).map(written);
    }
    let is_strong = matches!(setup.filling().as_str(), "cold" | "mp");
    let value = match id {
        "structure" if setup.found.len() == 1 => &setup.found[0],
        "pseudo_dir" => return setup.better_folder.clone(),
        "ecutrho" => return Some(written((setup.needed_density() / 10. - 1e-6).ceil() * 10.)),
        "nspin" => "on",
        "filling" if setup.crystal.is_metal() => "cold",
        "filling" => "gaussian",
        "degauss" => {
            if is_strong {
                "0.02"
            } else {
                "0.004"
            }
        }
        "nbnd" => return setup.usual_bands().map(|bands| bands.to_string()),
        "lspinorb" | "dipole" => "off",
        "tot_charge" => "0",
        "mixing_beta" => "0.7",
        "shift" => "none",
        "functional" => "files",
        "cell_dofree" => return setup.usual_freedom().map(str::to_ascii_lowercase),
        "disk_io" => "low",
        _ => return None,
    };
    Some(value.into())
}

/// What else has to be there, in the order in which it matters.
pub(super) fn notes(setup: &Setup, file: &str) -> Vec<Note> {
    let mut notes = vec![];
    let mut add = |is_problem: bool, text: String| notes.push(Note { text, is_problem });
    let task = setup.task();
    let input = &setup.input;
    if let Some(trouble) = &setup.trouble {
        add(true, trouble.clone());
    } else if setup.crystal.is_example && setup.found.is_empty() {
        add(
            true,
            "This is silicon as an example. Put a CIF, POSCAR or XYZ file with a cell into this folder to take \
             the structure from it, or change the cell and the atoms in the text."
                .into(),
        );
    }
    let labels = atoms::labels(input);
    if input.number("nat").is_some_and(|count| count != labels.len() as f64) && !labels.is_empty() {
        add(
            true,
            format!("nat is {}, but there are {} atoms.", input.get("nat").unwrap_or("?"), labels.len()),
        );
    }
    if input.number("ntyp").is_some_and(|count| count != setup.species.len() as f64) {
        let count = setup.species.len();
        add(true, format!("ntyp is {}, but ATOMIC_SPECIES has {count}.", input.get("ntyp").unwrap_or("?")));
    }
    let is_known = |label: &&&str| !setup.species.iter().any(|one| one.label.eq_ignore_ascii_case(label));
    if let Some(label) = labels.iter().find(is_known) {
        add(true, format!("{label} is missing in ATOMIC_SPECIES."));
    }
    if input.keys("lda_plus_u").iter().any(|key| key == "lda_plus_u") {
        add(true, "lda_plus_u is from old versions. From 7.1 on, U is in the card HUBBARD.".into());
    }
    if setup.species.iter().any(|one| one.look == Look::Unknown) {
        add(false, "Some pseudopotentials could not be looked at from here, so nothing checks them.".into());
    }
    if matches!(task, Task::Dos | Task::Bands) {
        add(
            false,
            "This is a second step. Run a single energy before, with the same name and folder for the results, \
             and the same cutoffs."
                .into(),
        );
    }
    if setup.number("tot_charge", 0.) != 0. && setup.word("assume_isolated") != "2d" {
        let text = "pw.x spreads the opposite charge evenly over the cell. Energies of different cells need a correction.";
        add(false, text.into());
    }
    if setup.word("restart_mode") == "restart" {
        add(
            false,
            "Going on needs the results of the run that stopped, with the same name and folder.".into(),
        );
    }
    let output = file.strip_suffix(".in").unwrap_or(file);
    add(false, format!("To start it with 8 cores: mpirun -np 8 pw.x -in {file} > {output}.out"));
    notes
}
