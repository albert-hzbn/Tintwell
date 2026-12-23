//! Trajectories (the C++ io/Trajectory): LAMMPS dump frames (element or type columns, Cartesian or scaled positions,
//! orthogonal or triclinic boxes, atoms sorted by id).

use super::format::parse_prefix_f64;
use super::{AtomSite, Structure, elements};

fn standard_symbol(symbol: &str) -> String {
    if symbol.is_empty() || !symbol.chars().all(|c| c.is_ascii_alphabetic()) {
        return symbol.to_string();
    }
    let mut chars = symbol.chars();
    let first = chars.next().unwrap().to_ascii_uppercase();
    std::iter::once(first).chain(chars.map(|c| c.to_ascii_lowercase())).collect()
}

fn blank(line: &str) -> bool {
    line.chars().all(|c| c == ' ' || c == '\t' || c == '\r')
}

/// `istream >> double` on one word.
fn read_double(word: &str) -> Option<f64> {
    parse_prefix_f64(word).map(|v| v.0)
}

/// Up to `max_frames` dump frames from the lines.
pub fn load_lammps_frames<'a>(
    lines: &mut dyn Iterator<Item = &'a str>,
    max_frames: usize,
) -> Result<Vec<Structure>, String> {
    let mut frames = Vec::new();
    let mut total = 0usize;
    let strip = |l: &'a str| l.strip_suffix('\r').unwrap_or(l);
    while frames.len() < max_frames {
        let Some(line) = lines.next() else { break };
        if blank(line) {
            continue;
        }
        if !line.starts_with("ITEM: TIMESTEP") {
            return Err(format!("Expected 'ITEM: TIMESTEP', got: {line}"));
        }
        lines.next().ok_or("Truncated LAMMPS dump: missing timestep value")?;
        if !lines.next().is_some_and(|l| l.starts_with("ITEM: NUMBER OF ATOMS")) {
            return Err("Expected 'ITEM: NUMBER OF ATOMS'".into());
        }
        let count_line = lines.next().ok_or("Truncated LAMMPS dump: missing atom count")?;
        let count = count_line
            .split_whitespace()
            .next()
            .map(super::text::strtol)
            .filter(|&(_, used)| used > 0)
            .map(|(v, _)| v);
        let count = match count {
            Some(n) if (1..=1_000_000).contains(&n) => n as usize,
            _ => return Err("Invalid LAMMPS atom count".into()),
        };
        total += count;
        if total > 10_000_000 || frames.len() >= 100_000 {
            return Err("Trajectory exceeds memory limit".into());
        }
        let box_line = lines
            .next()
            .filter(|l| l.starts_with("ITEM: BOX BOUNDS"))
            .ok_or("Expected 'ITEM: BOX BOUNDS'")?;
        let triclinic = box_line.contains("xy xz yz");
        let (mut lo, mut hi, mut tilt) = ([0.0f64; 3], [0.0f64; 3], [0.0f64; 3]);
        for axis in 0..3 {
            let row = lines.next().ok_or("Truncated LAMMPS box bounds")?;
            let w: Vec<&str> = row.split_whitespace().collect();
            let get = |k: usize| w.get(k).and_then(|x| read_double(x));
            let ok = if triclinic {
                match (get(0), get(1), get(2)) {
                    (Some(a), Some(b), Some(c)) => {
                        lo[axis] = a;
                        hi[axis] = b;
                        tilt[axis] = c;
                        true
                    }
                    _ => false,
                }
            } else {
                match (get(0), get(1)) {
                    (Some(a), Some(b)) => {
                        lo[axis] = a;
                        hi[axis] = b;
                        true
                    }
                    _ => false,
                }
            };
            if !ok || !lo[axis].is_finite() || !hi[axis].is_finite() || !tilt[axis].is_finite() {
                return Err("Invalid LAMMPS box bounds".into());
            }
        }
        let header = lines
            .next()
            .map(strip)
            .filter(|l| l.starts_with("ITEM: ATOMS "))
            .ok_or("Expected 'ITEM: ATOMS <columns>'")?;
        let columns: Vec<&str> = header["ITEM: ATOMS ".len()..].split_whitespace().collect();
        let (mut element_col, mut x_col, mut y_col, mut z_col, mut id_col, mut type_col) =
            (-1i32, -1i32, -1i32, -1i32, -1i32, -1i32);
        for (i, &c) in columns.iter().enumerate() {
            let i = i as i32;
            match c {
                "element" => element_col = i,
                "id" => id_col = i,
                "type" => type_col = i,
                "x" | "xu" => x_col = i,
                "y" | "yu" => y_col = i,
                "z" | "zu" => z_col = i,
                _ => {}
            }
        }
        let mut scaled = false;
        if x_col < 0 || y_col < 0 || z_col < 0 {
            x_col = -1;
            y_col = -1;
            z_col = -1;
            for (i, &c) in columns.iter().enumerate() {
                let i = i as i32;
                match c {
                    "xs" | "xsu" => x_col = i,
                    "ys" | "ysu" => y_col = i,
                    "zs" | "zsu" => z_col = i,
                    _ => {}
                }
            }
            scaled = true;
        }
        if element_col < 0 && type_col < 0 {
            return Err("LAMMPS dump has neither an 'element' nor a 'type' column".into());
        }
        if x_col < 0 || y_col < 0 || z_col < 0 {
            return Err("LAMMPS dump is missing x/y/z (or xu, xs, xsu) position columns".into());
        }
        let mut frame = Structure::default();
        let (xy, xz, yz) = if triclinic { (tilt[0], tilt[1], tilt[2]) } else { (0.0, 0.0, 0.0) };
        let min4 = 0.0f64.min(xy).min(xz).min(xy + xz);
        let max4 = 0.0f64.max(xy).max(xz).max(xy + xz);
        let (xlo, xhi) = (lo[0] - min4, hi[0] - max4);
        let (ylo, yhi) = (lo[1] - 0.0f64.min(yz), hi[1] - 0.0f64.max(yz));
        frame.cell_offset = [xlo, ylo, lo[2]];
        frame.cell_vectors = [[xhi - xlo, 0.0, 0.0], [xy, yhi - ylo, 0.0], [xz, yz, hi[2] - lo[2]]];
        frame.has_unit_cell = true;
        let max_column = [element_col, x_col, y_col, z_col, id_col, type_col].into_iter().max().unwrap();
        let mut rows: Vec<(i64, AtomSite)> = Vec::with_capacity(count);
        for i in 0..count {
            let line = lines.next().ok_or("Truncated LAMMPS trajectory")?;
            let values: Vec<&str> = line.split_whitespace().collect();
            if values.len() as i32 <= max_column {
                return Err("LAMMPS atom row has too few columns".into());
            }
            // Changed for the editor: types without elements are shown as such.
            let symbol = if element_col >= 0 {
                standard_symbol(values[element_col as usize])
            } else {
                format!("Type {}", values[type_col as usize])
            };
            let coordinate = |col: i32, axis: &str| {
                read_double(values[col as usize])
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("Invalid LAMMPS {axis} coordinate"))
            };
            let mut p = [coordinate(x_col, "x")?, coordinate(y_col, "y")?, coordinate(z_col, "z")?];
            let z = elements::atomic_number(&symbol);
            if z == 0 && element_col >= 0 {
                return Err(format!("Unknown LAMMPS element: {symbol}"));
            }
            if scaled {
                let cv = frame.cell_vectors;
                let (fa, fb, fc) = (p[0], p[1], p[2]);
                for k in 0..3 {
                    p[k] = frame.cell_offset[k] + fa * cv[0][k] + fb * cv[1][k] + fc * cv[2][k];
                }
            }
            let mut atom = AtomSite::new(&symbol, p);
            atom.atomic_number = z;
            let id = if id_col >= 0 {
                let (v, used) = super::text::strtol(values[id_col as usize]);
                if used == 0 {
                    return Err("Invalid LAMMPS atom id".into());
                }
                v
            } else {
                i as i64
            };
            rows.push((id, atom));
        }
        rows.sort_by_key(|r| r.0);
        frame.atoms = rows.into_iter().map(|r| r.1).collect();
        frames.push(frame);
    }
    if frames.is_empty() {
        return Err("Trajectory contains no frames".into());
    }
    Ok(frames)
}
