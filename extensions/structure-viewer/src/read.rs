//! Finds out what kind of file it is, by its name and then by what is in it.

use std::path::Path;

use atomforge::{Structure, cif, lammps, molecular, occupancy, poscar, simulation, trajectory, xyz};

use crate::{programs, rows::Result};

type Reader = fn(&str) -> Result<Vec<Structure>>;

fn one(read: impl Fn(&str, &mut Structure) -> Result<()>, text: &str) -> Result<Vec<Structure>> {
    let mut structure = Structure::default();
    read(text, &mut structure)?;
    Ok(vec![structure])
}

/// Moves atoms that are outside of the cell into it.
fn inside(steps: Result<Vec<Structure>>) -> Result<Vec<Structure>> {
    let mut steps = steps?;
    steps.iter_mut().for_each(occupancy::wrap_atoms_into_primary_cell);
    Ok(steps)
}

fn cif_file(text: &str) -> Result<Vec<Structure>> {
    let mut structure = Structure::default();
    if !cif::read(text, &mut structure)? {
        return Err("it lists no atoms".into());
    }
    inside(Ok(vec![structure]))
}

/// XYZ files may have many steps, one after the other. The last may still be being written.
pub fn xyz_steps(text: &str) -> Result<Vec<Structure>> {
    let mut steps = vec![];
    let mut rest = text;
    loop {
        let blank = rest.lines().take_while(|line| line.trim().is_empty()).count();
        if !steps.is_empty() && blank == rest.lines().count() {
            return Ok(steps);
        }
        let count = rest.lines().nth(blank).and_then(|line| line.trim().parse::<usize>().ok()).unwrap_or(0);
        let mut ends = rest.match_indices('\n').map(|(at, _)| at + 1);
        let end = ends.nth(blank.saturating_add(count).saturating_add(1)).unwrap_or(rest.len());
        let mut structure = Structure::default();
        match xyz::read(&rest[..end], &mut structure) {
            Ok(()) => steps.push(structure),
            Err(_) if !steps.is_empty() => return Ok(steps),
            Err(reason) => return Err(reason),
        }
        rest = &rest[end..];
    }
}

/// Each part between these lines, which end a molecule or a step.
fn parts<'a>(text: &'a str, end: &'static str) -> impl Iterator<Item = &'a str> {
    let mut start = 0;
    let ends = text.match_indices(end).filter(|(at, _)| *at == 0 || text[..*at].ends_with('\n'));
    let mut ends: Vec<_> = ends.map(|(at, _)| at).collect();
    ends.push(text.len());
    ends.into_iter().map(move |at| {
        let part = &text[start..at];
        start = at + text[at..].find('\n').map_or(text.len() - at, |line| line + 1);
        part
    })
}

fn pdb(text: &str) -> Result<Vec<Structure>> {
    let has_atoms = |part: &&str| part.lines().any(|l| l.starts_with("ATOM") || l.starts_with("HETATM"));
    let mut steps = vec![];
    for part in parts(text, "ENDMDL").filter(has_atoms) {
        let mut structure = Structure::default();
        molecular::read_pdb(part, &mut structure)?;
        if let Some(cell) = molecular::pdb_cell(text) {
            // Not a cell but what is written if there is none.
            let is_real = cell[0][0] > 1.01 || cell[1][1] > 1.01;
            structure.has_unit_cell = is_real;
            structure.cell_vectors = cell;
        }
        steps.push(structure);
    }
    Ok(steps)
}

fn sdf(text: &str) -> Result<Vec<Structure>> {
    let has_atoms = |part: &&str| part.lines().count() > 4;
    let molecules = parts(text, "$$$$").filter(has_atoms);
    molecules.map(|part| Ok(one(molecular::read_mol, part)?.remove(0))).collect()
}

fn gaussian_input(text: &str) -> Result<Vec<Structure>> {
    one(molecular::read_gjf, text).or_else(|reason| {
        // Distances and angles instead of places. They come after the charge.
        let lines: Vec<_> = text.lines().collect();
        let is_charge = |line: &&str| {
            let words: Vec<_> = line.split([' ', ',', '\t']).filter(|w| !w.is_empty()).collect();
            words.len() >= 2 && words.iter().all(|word| word.trim().parse::<i32>().is_ok())
        };
        let at = lines.iter().position(is_charge).ok_or(reason.clone())?;
        let atoms = crate::zmatrix::read(&lines[at + 1..])?;
        Ok(vec![Structure { atoms, ..Default::default() }])
    })
}

fn animated_xsf(text: &str) -> Result<Vec<Structure>> {
    let single = |text: &str| Ok(vec![simulation::read_simulation_format(text, "xsf")?]);
    if !text.lines().any(|line| line.trim_start().starts_with("ANIMSTEPS")) {
        return single(text);
    }
    // `ATOMS 3` or `PRIMCOORD 3` starts step 3. What is before the first belongs to all, unless there is a
    // `PRIMVEC 3` too.
    let mut steps: Vec<(String, String)> = vec![];
    let mut head = String::new();
    let mut in_cell = false;
    for line in text.lines() {
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some("PRIMVEC"), step) => {
                in_cell = true;
                if step.is_some() {
                    head = head.split("PRIMVEC").next().unwrap_or_default().into();
                }
                head += "PRIMVEC\n";
                continue;
            }
            (Some(name @ ("ATOMS" | "PRIMCOORD")), _) => {
                in_cell = false;
                steps.push((head.clone(), format!("{name}\n")));
                continue;
            }
            (Some("CONVVEC"), _) => in_cell = true,
            _ => {}
        }
        match steps.last_mut().filter(|_| !in_cell) {
            Some((_, step)) => *step += &format!("{line}\n"),
            None => head += &format!("{line}\n"),
        }
    }
    let steps = steps.iter().map(|(head, step)| Ok(single(&format!("{head}{step}"))?.remove(0)));
    steps.collect()
}

fn simulation_input(text: &str, format: &str) -> Result<Vec<Structure>> {
    simulation::read_simulation_format(text, format).map(|structure| vec![structure])
}

/// By the name that a program always gives to this file.
fn by_name(name: &str) -> Option<Reader> {
    let has = |word: &str| name.contains(word);
    if has("xdatcar") {
        Some(|text| inside(programs::xdatcar(text)))
    } else if has("outcar") {
        Some(|text| inside(programs::outcar(text)))
    } else if has("poscar") || has("contcar") {
        Some(|text| inside(one(poscar::read, text)))
    } else if ["chgcar", "chg", "aeccar", "locpot", "elfcar", "parchg"].iter().any(|n| name.starts_with(n)) {
        Some(|text| inside(programs::vasp_head(text)))
    } else {
        None
    }
}

fn by_ending(ending: &str) -> Option<Reader> {
    Some(match ending {
        "cif" | "mcif" | "mmcif" => cif_file,
        "xyz" | "extxyz" => xyz_steps,
        "vasp" => |text| inside(one(poscar::read, text)),
        "pdb" | "ent" => pdb,
        "mol" | "mdl" | "sdf" | "sd" => sdf,
        "mol2" => |text| one(molecular::read_mol2, text),
        "gjf" | "com" | "gau" => gaussian_input,
        "xsf" | "axsf" => animated_xsf,
        "gen" => |text| simulation_input(text, "gen"),
        "cell" => |text| inside(simulation_input(text, "cell")),
        "pwi" => |text| inside(simulation_input(text, "pwi")),
        "data" | "lmp" | "lammps" => |text| one(lammps::read, text),
        "dump" | "lammpstrj" => |text| trajectory::load_lammps_frames(&mut text.lines(), usize::MAX),
        "cube" | "cub" => programs::cube,
        "molden" => programs::molden,
        "gro" => programs::gromacs,
        "fdf" => |text| inside(programs::siesta(text)),
        "nw" => programs::nwchem_input,
        "abi" => |text| inside(programs::abinit(text)),
        _ => return None,
    })
}

/// Many programs use the same endings, so these are told apart by what is in them.
fn by_content(text: &str) -> Option<Reader> {
    let has = |words: &str| text.contains(words);
    let lower: String = text.chars().take(200_000).collect::<String>().to_lowercase();
    let starts = |word: &str| lower.lines().any(|line| line.split_whitespace().next() == Some(word));
    Some(if has("Program PWSCF") {
        |text| inside(programs::espresso_output(text))
    } else if has("Entering Gaussian System") || has("Gaussian, Inc.") {
        programs::gaussian_output
    } else if has("* O   R   C   A *") {
        programs::orca_output
    } else if has("<modeling>") {
        |text| inside(programs::vasprun(text))
    } else if has("VRHFIN =") {
        |text| inside(programs::outcar(text))
    } else if has("Northwest Computational Chemistry Package") {
        programs::nwchem_output
    } else if has("Welcome to Q-Chem") || has("Standard Nuclear Orientation (Angstroms)") {
        programs::qchem_output
    } else if has("GAMESS VERSION") || has("COORDINATES OF ALL ATOMS ARE (ANGS)") {
        programs::gamess_output
    } else if has("ITEM: TIMESTEP") {
        |text| trajectory::load_lammps_frames(&mut text.lines(), usize::MAX)
    } else if starts("&system") && starts("atomic_positions") {
        |text| inside(simulation_input(text, "pwi"))
    } else if starts("&coord") || starts("&force_eval") || starts("&topology") {
        |text| inside(programs::cp2k(text))
    } else if starts("$molecule") {
        programs::qchem_input
    } else if starts("$coord") {
        programs::turbomole
    } else if starts("$data") {
        programs::gamess_input
    } else if starts("[molden") {
        programs::molden
    } else if starts("geometry") && starts("end") {
        programs::nwchem_input
    } else if lower
        .lines()
        .any(|line| line.starts_with('*') && line.contains("xyz") || line.starts_with("* int"))
    {
        programs::orca_input
    } else if starts("atom") || starts("atom_frac") {
        |text| inside(programs::aims(text))
    } else if starts("znucl") {
        |text| inside(programs::abinit(text))
    } else if lower.contains("%block atomiccoordinates") {
        |text| inside(programs::siesta(text))
    } else if starts("data_") || lower.contains("_atom_site_") {
        cif_file
    } else {
        return None;
    })
}

/// All steps of the structure in a file. There is at least one, and each has an atom.
pub fn read(path: &Path) -> Result<Vec<Structure>> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let ending = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let read = by_name(&name).or_else(|| by_ending(&ending)).or_else(|| by_content(&text));
    let mut steps = read.ok_or("no structure was found in it")?(&text)?;
    steps.retain(|step| !step.atoms.is_empty());
    // Outputs repeat the last one as the result.
    steps.dedup();
    if steps.is_empty() {
        return Err("there are no atoms in it".into());
    }
    let is_finite = |step: &Structure| {
        step.atoms.iter().all(|atom| atom.position().iter().all(|v| v.is_finite()))
            && step.cell_vectors.iter().flatten().all(|v| v.is_finite())
    };
    if !steps.iter().all(is_finite) {
        return Err("some of its numbers are too large".into());
    }
    Ok(steps)
}
