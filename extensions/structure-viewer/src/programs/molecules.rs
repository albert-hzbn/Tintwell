//! Programs for molecules: Gaussian, ORCA, NWChem, Q-Chem, GAMESS, Turbomole, Molden and cube files.

use atomforge::Structure;

use super::{Steps, crystal, molecule_of, three, words};
use crate::rows::*;

/// `number, element, kind, x, y, z`, as Gaussian writes it.
pub fn gaussian_output(text: &str) -> Steps {
    let lines: Vec<_> = text.lines().collect();
    let steps = |heading: &str| -> Vec<Structure> {
        let found = lines.iter().enumerate().filter(|(_, line)| line.trim() == heading);
        let steps = found.map(|(at, _)| {
            let mut edges = vec![];
            let mut atoms = vec![];
            for line in lines.iter().skip(at + 5) {
                let all = numbers(line);
                let [_, kind, .., x, y, z] = all[..] else { break };
                match kind as i32 {
                    // These are the edges of a crystal.
                    -2 => edges.push([x, y, z]),
                    kind => atoms.push(atom(kind, [x, y, z])),
                }
            }
            match edges[..] {
                [a, b, c] => crystal([a, b, c], atoms),
                _ => molecule_of(atoms),
            }
        });
        steps.collect()
    };
    let all = steps("Input orientation:");
    let is_crystal = all.first().is_some_and(|step| step.has_unit_cell);
    let standard = steps("Standard orientation:");
    Ok(if standard.is_empty() || is_crystal { all } else { standard })
}

/// Tables of atoms that have the element in one column and the place in others.
fn tables(text: &str, heading: &str, skip: usize, kind: usize, place: usize, scale: f64) -> Vec<Structure> {
    let lines: Vec<_> = text.lines().collect();
    let found = lines.iter().enumerate().filter(|(_, line)| line.contains(heading));
    let steps = found.map(|(at, _)| {
        molecule_of(table(&lines, at, skip, |words| {
            Some(atom(element(words.get(kind)?)?, scaled(point_at(words, place)?, scale)))
        }))
    });
    steps.collect()
}

pub fn orca_output(text: &str) -> Steps {
    Ok(tables(text, "CARTESIAN COORDINATES (ANGSTROEM)", 1, 0, 1, 1.))
}

pub fn nwchem_output(text: &str) -> Steps {
    let steps = tables(text, "Output coordinates in angstroms", 3, 1, 3, 1.);
    Ok(if steps.is_empty() { tables(text, "Output coordinates in a.u.", 3, 1, 3, BOHR) } else { steps })
}

pub fn qchem_output(text: &str) -> Steps {
    Ok(tables(text, "Standard Nuclear Orientation (Angstroms)", 2, 1, 2, 1.))
}

pub fn gamess_output(text: &str) -> Steps {
    let mut steps = tables(text, "COORDINATES (BOHR)", 1, 0, 2, BOHR);
    steps.truncate(1);
    steps.extend(tables(text, "COORDINATES OF ALL ATOMS ARE (ANGS)", 2, 0, 2, 1.));
    Ok(steps)
}

/// What is between the line of a heading and one that ends it. Comments are left out.
pub(super) fn block(
    text: &str,
    heading: impl Fn(&str) -> bool,
    end: impl Fn(&str) -> bool,
) -> Option<Vec<&str>> {
    let mut lines = text.lines();
    lines.find(|line| heading(&line.trim().to_lowercase()))?;
    let is_comment = |line: &&str| !line.trim_start().starts_with(['#', '!']);
    Some(lines.take_while(|line| !end(&line.trim().to_lowercase())).filter(is_comment).collect())
}

pub fn orca_input(text: &str) -> Steps {
    let heading = text.lines().map(str::trim).find(|line| line.starts_with('*') && line.len() > 1);
    let heading = heading.ok_or("there are no atoms in the input")?.to_lowercase();
    let kind = heading[1..].split_whitespace().next().unwrap_or_default().to_owned();
    if kind.ends_with("file") {
        return Err(format!(
            "the atoms are in another file: {}",
            heading.split_whitespace().last().unwrap_or("")
        ));
    }
    let rows = block(text, |line| line == heading, |line| line.starts_with('*')).unwrap_or_default();
    if kind != "int" && kind != "internal" {
        return Ok(vec![molecule_of(molecule(&rows, 1.)?)]);
    }
    // `El 1 2 3 distance angle angle`, with 0 for what does not exist.
    let rows: Vec<_> = rows.iter().map(|line| words(line)).filter(|words| words.len() >= 7).collect();
    let row = |(index, w): (usize, &Vec<&str>)| match index {
        0 => w[0].to_owned(),
        1 => [w[0], w[1], w[4]].join(" "),
        2 => [w[0], w[1], w[4], w[2], w[5]].join(" "),
        _ => [w[0], w[1], w[4], w[2], w[5], w[3], w[6]].join(" "),
    };
    let rows: Vec<_> = rows.iter().enumerate().map(row).collect();
    let rows: Vec<_> = rows.iter().map(String::as_str).collect();
    Ok(vec![molecule_of(crate::zmatrix::read(&rows)?)])
}

pub fn qchem_input(text: &str) -> Steps {
    let rows = block(text, |line| line == "$molecule", |line| line.starts_with("$end"));
    let rows = rows.ok_or("there is no molecule in the input")?;
    // The charge comes first.
    Ok(vec![molecule_of(molecule(rows.get(1..).unwrap_or_default(), 1.)?)])
}

pub fn gamess_input(text: &str) -> Steps {
    let rows = block(text, |line| line == "$data", |line| line.starts_with("$end")).unwrap_or_default();
    // After a title and the symmetry: `C  6.0  x  y  z`. The rest is about the basis.
    let scale = if text.to_lowercase().contains("units=bohr") { BOHR } else { 1. };
    let atoms = rows.iter().skip(2).filter_map(|line| {
        let words = words(line);
        let number = words.get(1).and_then(|w| number(w))?;
        element(words[0]).filter(|z| *z as f64 == number)?;
        Some(atom(number as i32, scaled(point_at(&words, 2)?, scale)))
    });
    Ok(vec![molecule_of(atoms.collect())])
}

pub fn nwchem_input(text: &str) -> Steps {
    let is_heading = |line: &str| line.split_whitespace().next() == Some("geometry");
    let heading = text.lines().map(|line| line.trim().to_lowercase()).find(|line| is_heading(line));
    let heading = heading.ok_or("there is no geometry in the input")?;
    let is_bohr =
        ["au", "a.u.", "bohr", "atomic"].iter().any(|u| heading.split_whitespace().any(|w| w == *u));
    let rows = block(text, is_heading, |line| line == "end").unwrap_or_default();
    if rows.iter().any(|line| line.trim().to_lowercase().starts_with("zmat")) {
        let inside = |line: &str| line.starts_with("zmat");
        let rows = block(&rows.join("\n"), inside, |line| line == "end").map(|r| r.join("\n"));
        let rows = rows.unwrap_or_default();
        return Ok(vec![molecule_of(crate::zmatrix::read(&rows.lines().collect::<Vec<_>>())?)]);
    }
    let atoms = rows.iter().filter_map(|line| {
        let words = words(line);
        let place = point_at(&words, 1)?;
        Some(atom(element(words[0])?, scaled(place, if is_bohr { BOHR } else { 1. })))
    });
    Ok(vec![molecule_of(atoms.collect())])
}

pub fn turbomole(text: &str) -> Steps {
    let heading = text.lines().find(|line| line.trim_start().starts_with("$coord")).unwrap_or_default();
    let is_angstrom = heading.contains("angs");
    let rows =
        block(text, |line| line.starts_with("$coord"), |line| line.starts_with('$')).unwrap_or_default();
    let scale = if is_angstrom { 1. } else { BOHR };
    let atoms = rows.iter().filter_map(|line| {
        let words = words(line);
        Some(atom(element(words.get(3)?)?, scaled(point_at(&words, 0)?, scale)))
    });
    let mut structure = molecule_of(atoms.collect());
    if let Some(rows) = block(text, |line| line.starts_with("$lattice"), |line| line.starts_with('$')) {
        let is_angstrom = text.lines().any(|line| line.starts_with("$lattice") && line.contains("angs"));
        let scale = if is_angstrom { 1. } else { BOHR };
        three(&rows, 0).into_iter().for_each(|cell| set_cell(&mut structure, cell.map(|r| scaled(r, scale))));
    }
    Ok(vec![structure])
}

pub fn molden(text: &str) -> Steps {
    // Steps of an optimization, if there are any.
    let end = |line: &str| line.starts_with('[');
    if let Some(rows) = block(text, |line| line.starts_with("[geometries]"), end) {
        let steps = crate::read::xyz_steps(&rows.join("\n"));
        if steps.as_ref().is_ok_and(|steps| !steps.is_empty()) {
            return steps;
        }
    }
    let heading = text.lines().map(str::to_lowercase).find(|line| line.trim().starts_with("[atoms]"));
    let is_bohr = !heading.unwrap_or_default().contains("ang");
    let rows = block(text, |line| line.starts_with("[atoms]"), end).unwrap_or_default();
    let atoms = rows.iter().filter_map(|line| {
        let words = words(line);
        let kind = words.get(2)?.parse().ok().filter(|kind| (0..=118).contains(kind))?;
        Some(atom(kind, scaled(point_at(&words, 3)?, if is_bohr { BOHR } else { 1. })))
    });
    Ok(vec![molecule_of(atoms.collect())])
}

/// The atoms of a Gaussian cube, and the box of its numbers.
pub fn cube(text: &str) -> Steps {
    let mut lines = text.lines().skip(2);
    let mut next = || numbers(lines.next().unwrap_or_default());
    let head = next();
    let [count, x, y, z, ..] = head[..] else { return Err("this is no Gaussian cube".into()) };
    let mut cell = [[0.; 3]; 3];
    let mut scale = BOHR;
    for edge in &mut cell {
        let row = next();
        let [n, x, y, z, ..] = row[..] else { return Err("the cube has no box".into()) };
        // A negative number of points says that all is in angstrom.
        scale = if n < 0. { 1. } else { BOHR };
        *edge = scaled([x, y, z], n.abs() * scale);
    }
    let atoms = (0..count.abs().min(5e6) as usize).map_while(|_| {
        let row = next();
        let [kind, _, x, y, z, ..] = row[..] else { return None };
        Some(atom(kind as i32, scaled([x, y, z], scale)))
    });
    let mut structure = crystal(cell, atoms.collect());
    structure.cell_offset = scaled([x, y, z], scale);
    structure.pbc = [false; 3];
    Ok(vec![structure])
}
