//! VASP: POSCAR heads, XDATCAR, OUTCAR and vasprun.xml.

use atomforge::{Structure, poscar};

use super::{Steps, after, crystal, three};
use crate::rows::*;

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
