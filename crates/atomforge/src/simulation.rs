//! Inputs of simulation codes (the C++ io/SimulationFormats): Quantum
//! ESPRESSO pw.x (pwi), CASTEP .cell, DFTB+ .gen, XCrySDen .xsf (read and
//! write) and a CP2K &SUBSYS section (written).

mod castep;
mod espresso;

use castep::read_cell;
pub use espresso::ibrav_cell;
use espresso::read_pwi;

use super::{AtomSite, Structure, elements};

use super::text::{lines, stod_used, strtol, words};

const BOHR: f64 = 0.529177210903;

fn canonical(format: &str) -> String {
    let f = format.to_ascii_lowercase();
    if f == "pwscf" || f == "pwi" || f == "in" { "pwi".into() } else { f }
}

/// An element symbol from a label such as "Fe1", "fe" or "Fe_up".
fn element_from(label: &str) -> String {
    let mut letters = String::new();
    for c in label.chars() {
        if !c.is_ascii_alphabetic() {
            break;
        }
        letters.push(c);
        if letters.len() == 2 {
            break;
        }
    }
    if letters.is_empty() {
        return String::new();
    }
    let mut chars: Vec<char> = letters.chars().collect();
    chars[0] = chars[0].to_ascii_uppercase();
    if chars.len() == 2 {
        chars[1] = chars[1].to_ascii_lowercase();
        let two: String = chars.iter().collect();
        if elements::atomic_number(&two) > 0 {
            return two;
        }
        chars.truncate(1);
    }
    let one: String = chars.iter().collect();
    if elements::atomic_number(&one) > 0 { one } else { String::new() }
}

fn atom(label: &str, position: [f64; 3]) -> Result<AtomSite, String> {
    let mut symbol = element_from(label);
    if symbol.is_empty() {
        let (z, used) = strtol(label);
        if used == label.len() && used > 0 && (1..=118).contains(&z) {
            symbol = elements::symbol(z as i32).to_string();
        }
    }
    if symbol.is_empty() {
        return Err(format!("Unknown element '{label}'"));
    }
    Ok(AtomSite::new(&symbol, position))
}

fn from_fractional(s: &Structure, f: [f64; 3]) -> [f64; 3] {
    let mut x = [0.0; 3];
    for r in 0..3 {
        for c in 0..3 {
            x[c] += f[r] * s.cell_vectors[r][c];
        }
    }
    x
}

// ---------------------------------------------------------------- readers

/// std::stod after replacing Fortran exponents (d, D); the whole word.
fn to_number(w: &str) -> Result<f64, String> {
    let t: String = w.chars().map(|c| if c == 'd' || c == 'D' { 'e' } else { c }).collect();
    let (v, used) = stod_used(&t)?;
    if used != t.len() {
        return Err(format!("'{w}' is not a number"));
    }
    Ok(v)
}

fn vector3(t: &[&str], from: usize) -> Result<[f64; 3], String> {
    if t.len() < from + 3 {
        return Err("Expected three numbers".into());
    }
    Ok([to_number(t[from])?, to_number(t[from + 1])?, to_number(t[from + 2])?])
}

fn line_at<'a>(lines: &[&'a str], i: usize) -> Result<&'a str, String> {
    lines.get(i).copied().ok_or_else(|| "The file ends early".to_string())
}

fn stol(word: Option<&&str>) -> Result<i64, String> {
    let w = word.ok_or("Missing number")?;
    let (v, used) = strtol(w);
    if used == 0 {
        return Err(format!("'{w}' is not a number"));
    }
    Ok(v)
}

fn set_cell(s: &mut Structure, rows: [[f64; 3]; 3]) {
    s.has_unit_cell = true;
    s.cell_vectors = rows;
}

fn read_xsf(text: &str, s: &mut Structure) -> Result<(), String> {
    let lines = lines(text, true);
    let mut rows = [[0.0; 3]; 3];
    let mut have_cell = false;
    let mut pbc = [true; 3];
    let mut i = 0;
    while i < lines.len() {
        let t = words(lines[i]);
        if t.is_empty() || t[0].starts_with('#') {
            i += 1;
            continue;
        }
        match t[0] {
            "SLAB" => pbc = [true, true, false],
            "POLYMER" => pbc = [true, false, false],
            "MOLECULE" => pbc = [false; 3],
            "PRIMVEC" => {
                for r in 0..3 {
                    rows[r] = vector3(&words(line_at(&lines, i + 1 + r)?), 0)?;
                }
                have_cell = true;
                i += 3;
            }
            "PRIMCOORD" => {
                let header = words(line_at(&lines, i + 1)?);
                let n = stol(header.first())?;
                for k in 0..n.max(0) as usize {
                    let a = words(line_at(&lines, i + 2 + k)?);
                    let label = a.first().ok_or("Missing atom")?;
                    s.atoms.push(atom(label, vector3(&a, 1)?)?);
                }
                i += 1 + n.max(0) as usize;
            }
            "ATOMS" => {
                let mut k = i + 1;
                while k < lines.len() {
                    let a = words(lines[k]);
                    if a.len() < 4
                        || (a[0].as_bytes()[0].is_ascii_alphabetic() && element_from(a[0]).is_empty())
                    {
                        break;
                    }
                    match vector3(&a, 1).and_then(|p| atom(a[0], p)) {
                        Ok(site) => s.atoms.push(site),
                        Err(_) => break,
                    }
                    i = k;
                    k += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if have_cell {
        set_cell(s, rows);
        s.pbc = pbc;
    }
    Ok(())
}

fn read_gen(text: &str, s: &mut Structure) -> Result<(), String> {
    let lines: Vec<&str> = lines(text, true)
        .into_iter()
        .filter(|line| {
            let t = words(line);
            !t.is_empty() && !t[0].starts_with('#')
        })
        .collect();
    let header = words(line_at(&lines, 0)?);
    let n = stol(header.first())?;
    let kind_char = header.get(1).ok_or("Missing geometry type")?.as_bytes()[0].to_ascii_uppercase();
    let kinds = words(line_at(&lines, 1)?);
    let mut raw = Vec::new();
    for k in 0..n.max(0) as usize {
        let a = words(line_at(&lines, 2 + k)?);
        let kind = stol(a.get(1))?;
        if kind < 1 || kind > kinds.len() as i64 {
            return Err("Species index out of range".into());
        }
        raw.push((kinds[(kind - 1) as usize].to_string(), vector3(&a, 2)?));
    }
    let n = n.max(0) as usize;
    if kind_char == b'S' || kind_char == b'F' {
        let origin = vector3(&words(line_at(&lines, 2 + n)?), 0)?;
        let mut rows = [[0.0; 3]; 3];
        for r in 0..3 {
            rows[r] = vector3(&words(line_at(&lines, 3 + n + r)?), 0)?;
        }
        set_cell(s, rows);
        s.cell_offset = origin;
    }
    for (symbol, position) in raw {
        let p = if kind_char == b'F' { from_fractional(s, position) } else { position };
        s.atoms.push(atom(&symbol, p)?);
    }
    Ok(())
}

pub fn read_simulation_format(text: &str, format: &str) -> Result<Structure, String> {
    let mut s = Structure::default();
    let result = match canonical(format).as_str() {
        "xsf" => read_xsf(text, &mut s),
        "gen" => read_gen(text, &mut s),
        "cell" => read_cell(text, &mut s),
        "pwi" => read_pwi(text, &mut s),
        _ => Err(format!("Unknown simulation format {format}")),
    }
    .and_then(|_| if s.atoms.is_empty() { Err("No atoms found".to_string()) } else { Ok(()) });
    match result {
        Ok(()) => Ok(s),
        Err(e) => Err(format!("Could not read the {format} file: {e}")),
    }
}
