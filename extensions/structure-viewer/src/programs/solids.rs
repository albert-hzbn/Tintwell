//! Programs for solids: Quantum ESPRESSO, FHI-aims, CP2K, SIESTA, ABINIT and GROMACS.

use std::collections::HashMap;

use atomforge::Structure;

use super::{Steps, With, after, crystal, molecule_of, molecules::block, three, words};
use crate::rows::*;

/// How long a unit such as `(angstrom)` or `alat= 10.2` is in angstrom. None for parts of the cell.
fn unit(line: &str, alat: f64) -> Option<f64> {
    let line = line.to_lowercase();
    if line.contains("crystal") {
        None
    } else if line.contains("bohr") {
        Some(BOHR)
    } else if line.contains("angstrom") {
        Some(1.)
    } else {
        Some(
            line.split_once('=')
                .and_then(|(_, n)| numbers(&n.replace(')', " ")).first().copied())
                .map_or(alat, |n| n * BOHR),
        )
    }
}

pub fn espresso_output(text: &str) -> Steps {
    let lines: Vec<_> = text.lines().collect();
    let (mut alat, mut cell) = (1., None);
    let mut steps: Vec<Structure> = vec![];
    for (at, line) in lines.iter().enumerate() {
        let start = line.trim_start();
        if start.starts_with("lattice parameter (alat)") {
            alat = numbers(after(line, "=")).first().map_or(alat, |n| n * BOHR);
        } else if start.starts_with("crystal axes:") {
            let rows: Vec<_> =
                lines[at + 1..].iter().take(3).filter_map(|l| point(after(after(l, "="), "("))).collect();
            if let [a, b, c] = rows[..] {
                cell = Some([a, b, c].map(|row| scaled(row, alat)));
            }
        } else if line.starts_with("CELL_PARAMETERS") {
            let scale = unit(line, alat).unwrap_or(1.);
            cell = three(&lines, at + 1).map(|rows| rows.map(|row| scaled(row, scale))).or(cell);
        } else if start.starts_with("site n.") && line.contains("alat units") && steps.is_empty() {
            let atoms = table(&lines, at, 0, |words| {
                // `1  Si  tau(   1) = (   0.0   0.0   0.0  )`
                let line = words.join(" ");
                let place = point(after(after(&line, "="), "("))?;
                Some(atom(element(words.get(1)?).unwrap_or(0), scaled(place, alat)))
            });
            steps.push(crystal(cell.ok_or("the output has no cell")?, atoms));
        } else if line.starts_with("ATOMIC_POSITIONS") {
            let cell = cell.ok_or("the output has no cell")?;
            let scale = unit(line, alat);
            let atoms = table(&lines, at, 0, |words| {
                let place = point_at(words, 1)?;
                let place = scale.map_or_else(|| in_cell(&cell, place), |scale| scaled(place, scale));
                Some(atom(element(words[0])?, place))
            });
            steps.push(crystal(cell, atoms));
        }
    }
    Ok(steps)
}

pub fn aims(text: &str) -> Steps {
    let mut edges = vec![];
    let mut atoms = vec![];
    for line in text.lines() {
        let words = words(line);
        match words.first() {
            Some(&"lattice_vector") => edges.extend(point_at(&words, 1)),
            Some(&("atom" | "atom_frac")) => {
                let place = point_at(&words, 1).ok_or("an atom has no place")?;
                let name = words.get(4).ok_or("an atom has no element")?;
                let kind = element(name).ok_or_else(|| format!("{name} is no element"))?;
                atoms.push((kind, place, words[0] == "atom_frac"));
            }
            _ => {}
        }
    }
    let cell = <[Point; 3]>::try_from(edges).ok();
    let place = |(kind, at, is_part): (i32, Point, bool)| {
        atom(kind, cell.as_ref().filter(|_| is_part).map_or(at, |cell| in_cell(cell, at)))
    };
    let atoms = atoms.into_iter().map(place).collect();
    Ok(vec![cell.map_or_else(Structure::default, |cell| crystal(cell, vec![])).with(atoms)])
}

/// A line of numbers of a CP2K input, with its unit if it has one.
fn cp2k_numbers(line: &str) -> Vec<f64> {
    let scale = if line.to_lowercase().contains("[bohr]") { BOHR } else { 1. };
    let words = line.split_whitespace().skip(1).filter(|word| !word.starts_with('['));
    words.map_while(number).map(|value| value * scale).collect()
}

pub fn cp2k(text: &str) -> Steps {
    let section = |name: &str| {
        let (start, end) = (format!("&{name}"), "&end");
        let is_start = |line: &str| line.split_whitespace().next() == Some(start.as_str());
        block(text, is_start, |line| line.starts_with(end)).unwrap_or_default()
    };
    let (mut edges, mut lengths, mut angles) = (vec![], None, [90.; 3]);
    for line in section("cell") {
        let values = cp2k_numbers(line);
        let [x, y, z, ..] = values[..] else { continue };
        match line.split_whitespace().next().unwrap_or_default().to_lowercase().as_str() {
            "a" | "b" | "c" => edges.push([x, y, z]),
            "abc" => lengths = Some([x, y, z]),
            "alpha_beta_gamma" => angles = [x, y, z],
            _ => {}
        }
    }
    let cell = <[Point; 3]>::try_from(edges).ok().or_else(|| cell_from(lengths?, angles));
    let (mut scale, mut is_part) = (1., false);
    let mut atoms = vec![];
    for line in section("coord") {
        let words = words(line);
        match words.first().map(|word| word.to_lowercase()).as_deref() {
            Some("unit") => scale = if line.to_lowercase().contains("bohr") { BOHR } else { 1. },
            Some("scaled") => {
                is_part = !words.get(1).is_some_and(|w| w.to_lowercase().trim_matches('.').starts_with('f'))
            }
            Some(_) => atoms.extend(point_at(&words, 1).map(|place| (element(words[0]).unwrap_or(0), place))),
            None => {}
        }
    }
    if atoms.is_empty() {
        let other = text.lines().find(|line| line.trim().to_lowercase().starts_with("coord_file_name"));
        let other =
            other.map(|line| format!("the atoms are in another file: {}", words(line)[1..].join(" ")));
        return Err(other.unwrap_or_else(|| "there are no atoms in the input".into()));
    }
    let place = |(kind, at): (i32, Point)| match &cell {
        Some(cell) if is_part => atom(kind, in_cell(cell, at)),
        _ => atom(kind, scaled(at, scale)),
    };
    let atoms = atoms.into_iter().map(place).collect();
    Ok(vec![cell.map_or_else(Structure::default, |cell| crystal(cell, vec![])).with(atoms)])
}

pub fn siesta(text: &str) -> Steps {
    // Case, dashes, dots and underscores do not matter in names.
    let plain = |name: &str| name.to_lowercase().replace(['-', '_', '.'], "");
    let value = |name: &str| {
        let found =
            text.lines().find(|line| line.split_whitespace().next().is_some_and(|w| plain(w) == name));
        found.map(|line| words(line)[1..].join(" "))
    };
    let rows = |name: &str| {
        let is_start = |line: &str| {
            let mut words = line.split_whitespace();
            words.next() == Some("%block") && words.next().is_some_and(|w| plain(w) == name)
        };
        block(text, is_start, |line| line.starts_with("%endblock"))
    };
    let constant = value("latticeconstant").and_then(|line| {
        let number = *numbers(&line).first()?;
        Some(if line.to_lowercase().contains("bohr") { number * BOHR } else { number })
    });
    let cell = constant.map(|constant| {
        let given = rows("latticevectors").and_then(|rows| three(&rows, 0));
        let from_lengths = || {
            let row = numbers(rows("latticeparameters")?.first()?);
            cell_from([*row.first()?, *row.get(1)?, *row.get(2)?], [*row.get(3)?, *row.get(4)?, *row.get(5)?])
        };
        let cube = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        given.or_else(from_lengths).unwrap_or(cube).map(|row| scaled(row, constant))
    });
    let kinds: HashMap<_, _> = rows("chemicalspecieslabel")
        .unwrap_or_default()
        .iter()
        .filter_map(|line| Some((words(line).first()?.to_string(), words(line).get(1)?.parse::<i32>().ok()?)))
        .collect();
    let format = plain(&value("atomiccoordinatesformat").unwrap_or_default());
    let atoms = rows("atomiccoordinatesandatomicspecies").ok_or("there are no atoms in the input")?;
    let atoms = atoms.iter().filter_map(|line| {
        let words = words(line);
        // Kinds below zero are atoms that are not really there.
        let kind = kinds.get(*words.get(3)?).map_or(0, |kind| kind.abs());
        let place = point_at(&words, 0)?;
        let place = match (&cell, constant) {
            (Some(cell), _) if format.contains("fractional") || format.contains("scaledbylattice") => {
                in_cell(cell, place)
            }
            (_, Some(constant)) if format.contains("scaledcartesian") => scaled(place, constant),
            _ if format.contains("ang") => place,
            _ => scaled(place, BOHR),
        };
        Some(atom(kind, place))
    });
    let atoms = atoms.collect();
    Ok(vec![cell.map_or_else(Structure::default, |cell| crystal(cell, vec![])).with(atoms)])
}

pub fn abinit(text: &str) -> Steps {
    // Names and values follow each other in any way, and `3*1.5` is three times the same.
    let mut values: HashMap<String, Vec<f64>> = HashMap::new();
    let mut is_angstrom: Vec<String> = vec![];
    let mut name = String::new();
    for line in text.lines() {
        let line = line.split(['#', '!']).next().unwrap_or_default().replace('=', " ");
        for word in line.split_whitespace() {
            let (count, value) = word.split_once('*').unwrap_or(("1", word));
            if let (Some(count), Some(value)) = (number(count), number(value)) {
                let list = values.entry(name.clone()).or_default();
                list.extend(std::iter::repeat_n(value, count.clamp(0., 1e6) as usize));
            } else if word.to_lowercase().starts_with("ang") && values.contains_key(&name) && name != "angdeg"
            {
                is_angstrom.push(name.clone());
            } else if !word.to_lowercase().starts_with("bohr") {
                name = word.to_lowercase();
            }
        }
    }
    let get = |name: &str| values.get(name).map(Vec::as_slice);
    let scale = |name: &str| if is_angstrom.iter().any(|n| n == name) { 1. } else { BOHR };
    let rows = |list: &[f64]| list.as_chunks::<3>().0.to_vec();
    let lengths = match get("acell") {
        Some(&[a, b, c, ..]) => [a, b, c].map(|v| v * scale("acell")),
        _ => [BOHR; 3],
    };
    let edges = match (get("rprim").map(rows).as_deref(), get("angdeg")) {
        (Some(&[a, b, c, ..]), _) => [a, b, c],
        (None, Some(&[a, b, c, ..])) => cell_from([1.; 3], [a, b, c]).ok_or("the angles make no cell")?,
        _ => [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
    };
    let cell: [Point; 3] = std::array::from_fn(|i| scaled(edges[i], lengths[i]));
    let (kinds, types) = (get("znucl").unwrap_or_default(), get("typat").unwrap_or_default());
    let places = if let Some(parts) = get("xred") {
        rows(parts).into_iter().map(|part| in_cell(&cell, part)).collect()
    } else if let Some(places) = get("xcart") {
        rows(places).into_iter().map(|place| scaled(place, scale("xcart"))).collect()
    } else {
        rows(get("xangst").ok_or("there are no atoms in the input")?)
    };
    let kind = |index: usize| *types.get(index).unwrap_or(&1.) as usize;
    let atoms = places.into_iter().enumerate().map(|(index, place)| {
        atom(kinds.get(kind(index).wrapping_sub(1)).map_or(0, |kind| *kind as i32), place)
    });
    Ok(vec![crystal(cell, atoms.collect())])
}

/// GROMACS, in nanometers.
pub fn gromacs(text: &str) -> Steps {
    let lines: Vec<_> = text.lines().collect();
    let mut steps = vec![];
    let mut at = 0;
    while let Some(count) = lines.get(at + 1).and_then(|line| line.trim().parse::<usize>().ok()) {
        let Some(rows) = lines.get(at + 2..).and_then(|rest| rest.get(..count)) else { break };
        let mut atoms = vec![];
        for row in rows {
            let part = |from: usize, to: usize| row.get(from..to.min(row.len())).unwrap_or_default().trim();
            // The columns are as wide as the distance between the points.
            let first = row.get(20..).and_then(|rest| rest.find('.')).ok_or("an atom has no place")? + 20;
            let width = row[first + 1..].find('.').ok_or("an atom has no place")? + 1;
            let value = |i: usize| number(part(20 + i * width, 20 + (i + 1) * width));
            let (Some(x), Some(y), Some(z)) = (value(0), value(1), value(2)) else {
                return Err("an atom has no place".into());
            };
            let (residue, name) =
                (part(5, 10), part(10, 15).trim_start_matches(|c: char| c.is_ascii_digit()));
            // `CA` is calcium only if nothing else belongs to it.
            let is_ion = residue.trim_end_matches(['+', '-']) == name.trim_end_matches(['+', '-']);
            let is_long = is_ion || ["CL", "BR"].iter().any(|n| name.to_uppercase().starts_with(n));
            let kind = element(if is_long { name } else { name.get(..1).unwrap_or_default() });
            atoms.push(atom(kind.unwrap_or(0), scaled([x, y, z], 10.)));
        }
        let edges = lines.get(at + 2 + count).map(|line| numbers(line)).unwrap_or_default();
        let mut structure = molecule_of(atoms);
        if let [x, y, z, ..] = edges[..]
            && x * y * z != 0.
        {
            let more = |i: usize| edges.get(i).copied().unwrap_or(0.);
            let cell = [[x, more(3), more(4)], [more(5), y, more(6)], [more(7), more(8), z]];
            set_cell(&mut structure, cell.map(|row| scaled(row, 10.)));
        }
        steps.push(structure);
        at += count + 3;
    }
    Ok(steps)
}
