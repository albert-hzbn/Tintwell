//! Reading lines with numbers and atoms, which most formats have in one form or another.

use atomforge::{AtomSite, Structure, elements};

pub type Result<T> = std::result::Result<T, String>;
pub type Point = [f64; 3];

pub const BOHR: f64 = 0.529177210903;

/// A number as any of the programs writes it: also `1.5D-3` and `1/3`.
pub fn number(word: &str) -> Option<f64> {
    if !word.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) {
        return None;
    }
    if let Some((top, bottom)) = word.split_once('/') {
        return Some(number(top)? / number(bottom)?).filter(|v| v.is_finite());
    }
    word.replace(['d', 'D'], "e").parse().ok().filter(|v: &f64| v.is_finite())
}

/// All numbers of a line, up to the first word that is none. Fortran leaves no space before a minus when a
/// column is full.
pub fn numbers(line: &str) -> Vec<f64> {
    let mut all = vec![];
    for word in line.split(|c: char| c.is_whitespace() || c == ',') {
        let mut start = 0;
        for (at, _) in word.match_indices('-').filter(|(at, _)| *at > 0) {
            if !word[..at].ends_with(['e', 'E', 'd', 'D']) {
                match number(&word[start..at]) {
                    Some(value) => all.push(value),
                    None => return all,
                }
                start = at;
            }
        }
        match number(&word[start..]) {
            Some(value) => all.push(value),
            None if word.is_empty() => {}
            None => return all,
        }
    }
    all
}

pub fn point(line: &str) -> Option<Point> {
    let all = numbers(line);
    (all.len() >= 3).then(|| [all[0], all[1], all[2]])
}

/// The three numbers from word `first` on.
pub fn point_at(words: &[&str], first: usize) -> Option<Point> {
    let words = words.get(first..first + 3)?;
    Some([number(words[0])?, number(words[1])?, number(words[2])?])
}

pub fn scaled(point: Point, by: f64) -> Point {
    point.map(|v| v * by)
}

/// The element of a label such as `Fe`, `FE1`, `fe_up` or `26`.
pub fn element(label: &str) -> Option<i32> {
    if let Ok(number) = label.parse::<i32>() {
        return (1..=118).contains(&number).then_some(number);
    }
    let letters: String = label.chars().take_while(char::is_ascii_alphabetic).collect();
    let find = |length: usize| {
        let part = letters.get(..length)?.to_ascii_lowercase();
        let symbol = part[..1].to_ascii_uppercase() + &part[1..];
        Some(elements::atomic_number(&symbol)).filter(|z| *z > 0)
    };
    match letters.as_str() {
        "D" | "T" => Some(1),
        _ => find(2).or_else(|| find(1)),
    }
}

pub fn atom(number: i32, at: Point) -> AtomSite {
    AtomSite::new(elements::symbol(number), at)
}

pub fn set_cell(structure: &mut Structure, rows: [Point; 3]) {
    structure.has_unit_cell = true;
    structure.cell_vectors = rows;
}

/// A place given in parts of the edges of the cell.
pub fn in_cell(cell: &[Point; 3], part: Point) -> Point {
    std::array::from_fn(|i| (0..3).map(|edge| part[edge] * cell[edge][i]).sum())
}

pub fn cell_from(lengths: Point, angles: Point) -> Option<[Point; 3]> {
    let cell = atomforge::cif::cell_from_parameters(lengths, angles)?;
    Some([cell.col(0).to_array(), cell.col(1).to_array(), cell.col(2).to_array()])
}

/// The rows of a table below a heading, up to the first line that is no row. `skip` lines are between.
pub fn table<'a>(
    lines: &'a [&'a str],
    heading: usize,
    skip: usize,
    row: impl Fn(&[&str]) -> Option<AtomSite> + 'a,
) -> Vec<AtomSite> {
    let rows = lines.iter().skip(heading + 1 + skip);
    rows.map_while(|line| row(&line.split_whitespace().collect::<Vec<_>>())).collect()
}

/// Atoms as `El x y z`, or as distances and angles to others (a Z-matrix), whose variables may follow.
pub fn molecule(lines: &[&str], scale: f64) -> Result<Vec<AtomSite>> {
    let mut atoms = vec![];
    for (index, line) in lines.iter().enumerate() {
        let line = line.replace(',', " ");
        let words: Vec<_> = line.split_whitespace().collect();
        let Some(label) = words.first() else { continue };
        if atoms.is_empty() && words.len() < 4 {
            return crate::zmatrix::read(&lines[index..]);
        }
        // Some have the charge of the nucleus or a flag before the place.
        let place = point_at(&words, words.len().min(5) - 3).filter(|_| words.len() >= 5);
        let place =
            point_at(&words, 1).filter(|_| words.len() == 4).or(place).or_else(|| point_at(&words, 1));
        let place = place.ok_or_else(|| format!("no place is given for the atom {label}"))?;
        let number = element(label).ok_or_else(|| format!("{label} is no element"))?;
        atoms.push(atom(number, scaled(place, scale)));
    }
    Ok(atoms)
}
