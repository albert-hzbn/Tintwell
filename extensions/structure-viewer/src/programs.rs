//! What programs for quantum chemistry and molecular dynamics write and read, besides the formats that
//! AtomForge knows. Each reader gives all steps that the file has.

use std::collections::HashMap;

use atomforge::{AtomSite, Structure, poscar};

use crate::rows::*;

type Steps = Result<Vec<Structure>>;

fn molecule_of(atoms: Vec<AtomSite>) -> Structure {
    Structure { atoms, ..Default::default() }
}

fn crystal(cell: [Point; 3], atoms: Vec<AtomSite>) -> Structure {
    Structure { atoms, has_unit_cell: true, cell_vectors: cell, ..Default::default() }
}

fn three(lines: &[&str], from: usize) -> Option<[Point; 3]> {
    Some([point(lines.get(from)?)?, point(lines.get(from + 1)?)?, point(lines.get(from + 2)?)?])
}

fn words(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

/// What is behind the last `=` or `:`.
fn after<'a>(line: &'a str, mark: &str) -> &'a str {
    line.split_once(mark).map_or("", |(_, rest)| rest.trim())
}

// VASP

/// The structure before the numbers of a CHGCAR, LOCPOT and the like.
pub fn vasp_head(text: &str) -> Steps {
    // The numbers after it may be large, so only the head is looked at.
    let mut structure = Structure::default();
    poscar::read(text, &mut structure)?;
    Ok(vec![structure])
}

pub fn xdatcar(text: &str) -> Steps {
    let lines: Vec<_> = text.lines().collect();
    let mut steps: Vec<Structure> = vec![];
    let (mut head, mut count) = (0, 0);
    let mut at = 0;
    while at < lines.len() {
        if !lines[at].trim_start().to_lowercase().starts_with("direct") {
            at += 1;
            continue;
        }
        // If the cell changes, the seven lines before are there for each step.
        if steps.is_empty() || at >= head + 8 + count + 7 {
            head = at.checked_sub(7).ok_or("the head is missing")?;
            count = numbers(lines[at - 1]).iter().sum::<f64>() as usize;
        }
        if count == 0 || at + count >= lines.len() {
            break;
        }
        let part = [&lines[head..head + 7], &lines[at..=at + count]].concat().join("\n");
        let mut structure = Structure::default();
        poscar::read(&part, &mut structure)?;
        steps.push(structure);
        at += count + 1;
    }
    Ok(steps)
}

pub fn outcar(text: &str) -> Steps {
    let lines: Vec<_> = text.lines().collect();
    let (mut kinds, mut counts) = (vec![], vec![]);
    let mut cell = None;
    let (mut steps, mut first) = (vec![], None);
    for (at, line) in lines.iter().enumerate() {
        if line.contains("VRHFIN =") {
            kinds.push(after(line, "=").split(':').next().and_then(|name| element(name.trim())));
        } else if line.contains("ions per type =") {
            counts = numbers(after(line, "=")).iter().map(|n| *n as usize).collect();
        } else if line.contains("direct lattice vectors") {
            cell = three(&lines, at + 1).or(cell);
        } else if line.contains("position of ions in cartesian coordinates") && first.is_none() {
            first = Some((at + 1, cell));
        } else if line.contains("POSITION") && line.contains("TOTAL-FORCE") {
            steps.push((at + 2, cell));
        }
    }
    let kinds: Vec<_> = kinds.iter().zip(&counts).flat_map(|(kind, n)| vec![kind.unwrap_or(0); *n]).collect();
    if kinds.is_empty() {
        return Err("the OUTCAR does not say which atoms there are".into());
    }
    if steps.is_empty() {
        steps.extend(first);
    }
    let steps = steps.into_iter().filter_map(|(from, cell)| {
        let places: Vec<_> = lines[from..].iter().take(kinds.len()).map_while(|line| point(line)).collect();
        let atoms = kinds.iter().zip(&places).map(|(kind, place)| atom(*kind, *place)).collect();
        (places.len() == kinds.len()).then(|| crystal(cell.unwrap_or_default(), atoms))
    });
    Ok(steps.collect())
}

/// VASP writes each of these on a line of its own, so this need not take the whole file apart.
pub fn vasprun(text: &str) -> Steps {
    let (mut kinds, mut cell, mut places) = (vec![], vec![], vec![]);
    let mut steps: Vec<Structure> = vec![];
    let mut inside = "";
    for line in text.lines().map(str::trim) {
        if line.starts_with("<array name=\"atoms\"") {
            inside = "atoms";
        } else if line.starts_with("<varray name=\"basis\"") {
            (inside, cell) = ("basis", vec![]);
        } else if line.starts_with("<varray name=\"positions\"") {
            (inside, places) = ("positions", vec![]);
        } else if line.starts_with("</varray") || line.starts_with("</array") {
            if inside == "positions" && cell.len() == 3 && places.len() == kinds.len() {
                let cell = [cell[0], cell[1], cell[2]];
                let place = |(kind, part): (&i32, &Point)| atom(*kind, in_cell(&cell, *part));
                steps.push(crystal(cell, kinds.iter().zip(&places).map(place).collect()));
            }
            inside = "";
        } else if inside == "atoms" {
            let name = line.strip_prefix("<rc><c>").and_then(|rest| rest.split('<').next());
            kinds.extend(name.map(|name| element(name.trim()).unwrap_or(0)));
        } else if let Some(row) = line.strip_prefix("<v>").filter(|_| !inside.is_empty()) {
            let row = point(&row.replace('<', " <")).ok_or("a row of the file has no three numbers")?;
            if inside == "basis" { cell.push(row) } else { places.push(row) }
        }
    }
    Ok(steps)
}

// Quantum ESPRESSO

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

// Molecules in outputs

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

// Molecules in inputs

/// What is between the line of a heading and one that ends it. Comments are left out.
fn block(text: &str, heading: impl Fn(&str) -> bool, end: impl Fn(&str) -> bool) -> Option<Vec<&str>> {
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

// Crystals in inputs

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

trait With {
    fn with(self, atoms: Vec<AtomSite>) -> Self;
}

impl With for Structure {
    fn with(mut self, atoms: Vec<AtomSite>) -> Structure {
        self.atoms = atoms;
        self
    }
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
