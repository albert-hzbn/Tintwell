//! CASTEP `.cell` files.

use std::collections::BTreeMap;

use super::{BOHR, atom, element_from, from_fractional, set_cell, stol, to_number, vector3};
use crate::{
    Structure,
    text::{lines, words},
};

fn block<'a>(lines: &[&'a str], name: &str) -> Option<Vec<Vec<&'a str>>> {
    for (i, line) in lines.iter().enumerate() {
        let t = words(line);
        if t.len() >= 2 && t[0].eq_ignore_ascii_case("%block") && t[1].to_ascii_lowercase() == name {
            let mut out = Vec::new();
            for row_line in &lines[i + 1..] {
                let row = words(row_line);
                if !row.is_empty() && row[0].eq_ignore_ascii_case("%endblock") {
                    return Some(out);
                }
                if !row.is_empty() && !row[0].starts_with('!') && !row[0].starts_with('#') {
                    out.push(row);
                }
            }
            return Some(out);
        }
    }
    None
}

fn unit_scale(rows: &mut Vec<Vec<&str>>) -> f64 {
    if !rows.is_empty() && rows[0].len() == 1 && rows[0][0].as_bytes()[0].is_ascii_alphabetic() {
        let unit = rows[0][0].to_ascii_lowercase();
        rows.remove(0);
        if unit == "bohr" || unit == "a0" {
            return BOHR;
        }
        if unit == "nm" {
            return 10.0;
        }
    }
    1.0
}

fn spin_of(row: &[&str]) -> Result<f64, String> {
    for k in 4..row.len() {
        let word = row[k].to_ascii_lowercase();
        if !word.starts_with("spin") {
            continue;
        }
        let mut value = word[4..].to_string();
        let mut next = k + 1;
        if value.starts_with('=') || value.starts_with(':') {
            value = value[1..].to_string();
        } else if next < row.len() && (row[next] == "=" || row[next] == ":") {
            next += 1;
        }
        if value.is_empty() && next < row.len() {
            value = row[next].to_string();
        }
        if !value.is_empty() {
            return to_number(&value);
        }
    }
    Ok(0.0)
}

fn cell_entry(rows: &[Vec<&str>], r: usize, c: usize) -> Result<f64, String> {
    to_number(rows.get(r).and_then(|row| row.get(c)).ok_or("The block ends early")?)
}

pub(super) fn read_cell(text: &str, s: &mut Structure) -> Result<(), String> {
    let lines = lines(text, true);
    if let Some(mut lattice) = block(&lines, "lattice_cart") {
        let scale = unit_scale(&mut lattice);
        let mut rows = [[0.0; 3]; 3];
        for r in 0..3 {
            for c in 0..3 {
                rows[r][c] = cell_entry(&lattice, r, c)? * scale;
            }
        }
        set_cell(s, rows);
    } else {
        let mut abc = block(&lines, "lattice_abc").ok_or("No LATTICE_CART or LATTICE_ABC block")?;
        let scale = unit_scale(&mut abc);
        let (a, b, c) = (
            cell_entry(&abc, 0, 0)? * scale,
            cell_entry(&abc, 0, 1)? * scale,
            cell_entry(&abc, 0, 2)? * scale,
        );
        let rad = std::f64::consts::PI / 180.0;
        let (al, be, ga) =
            (cell_entry(&abc, 1, 0)? * rad, cell_entry(&abc, 1, 1)? * rad, cell_entry(&abc, 1, 2)? * rad);
        let cx = c * be.cos();
        let cy = c * (al.cos() - be.cos() * ga.cos()) / ga.sin();
        set_cell(
            s,
            [
                [a, 0.0, 0.0],
                [b * ga.cos(), b * ga.sin(), 0.0],
                [cx, cy, (c * c - cx * cx - cy * cy).max(0.0).sqrt()],
            ],
        );
    }
    if let Some(mut positions) = block(&lines, "positions_abs") {
        let scale = unit_scale(&mut positions);
        for row in &positions {
            let x = vector3(row, 1)?;
            let mut site =
                atom(row.first().ok_or("Missing atom")?, [x[0] * scale, x[1] * scale, x[2] * scale])?;
            site.magmom = spin_of(row)?;
            s.atoms.push(site);
        }
    } else {
        let positions = block(&lines, "positions_frac").ok_or("No POSITIONS_ABS or POSITIONS_FRAC block")?;
        for row in &positions {
            let p = from_fractional(s, vector3(row, 1)?);
            let mut site = atom(row.first().ok_or("Missing atom")?, p)?;
            site.magmom = spin_of(row)?;
            s.atoms.push(site);
        }
    }
    let constraints = block(&lines, "ionic_constraints").unwrap_or_default();
    let mut by_species: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, a) in s.atoms.iter().enumerate() {
        by_species.entry(a.symbol.clone()).or_default().push(i);
    }
    for row in &constraints {
        if row.len() < 6 {
            continue;
        }
        let symbol = element_from(row[1]);
        let index = stol(row.get(2))?;
        let Some(list) = by_species.get(&symbol) else { continue };
        if index < 1 || index > list.len() as i64 {
            continue;
        }
        let d = vector3(row, 3)?;
        for k in 0..3 {
            if d[k].abs() > 0.5 && d[(k + 1) % 3].abs() < 1e-9 && d[(k + 2) % 3].abs() < 1e-9 {
                s.atoms[list[(index - 1) as usize]].fixed |= 1 << k;
            }
        }
    }
    Ok(())
}
