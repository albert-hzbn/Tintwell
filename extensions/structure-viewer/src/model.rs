//! Makes a picture in space of a structure.

use std::collections::{BTreeMap, HashMap};

use extension::Seen;
use space::{Ball, Color, Line, Quat, Scene, Stick, Vec3};

use atomforge::{Structure, elements};

#[derive(Clone, Copy, PartialEq)]
pub enum Style {
    BallsAndSticks,
    Balls,
    Sticks,
}

/// Bonds are as long as the radii of both atoms, and a little more.
const LONGER: f32 = 1.18;
const SHORTEST: f32 = 0.1;
/// More would take too long to draw while it turns.
const MOST_ATOMS: usize = 3_000_000;

struct Atom {
    at: Vec3,
    number: i32,
    color: Color,
    radius: f32,
}

fn color(structure: &Structure, index: usize) -> Color {
    let atom = &structure.atoms[index];
    if atom.atomic_number > 0 {
        // Carbon would be hard to see on a dark window.
        let lighter = (0.42 - atom.r.max(atom.g).max(atom.b)).max(0.);
        return [atom.r, atom.g, atom.b].map(|c| ((c + lighter) * 255.).round() as u8);
    }
    // Kinds that are only numbers.
    const COLORS: [Color; 6] =
        [[230, 126, 34], [52, 152, 219], [46, 204, 113], [155, 89, 182], [241, 196, 15], [149, 165, 166]];
    let number = atom.symbol.bytes().fold(0usize, |sum, b| sum.wrapping_mul(10) + b as usize);
    COLORS[number % COLORS.len()]
}

fn is_metal(number: i32) -> bool {
    !matches!(number, 0..=2 | 5..=10 | 14..=18 | 32..=36 | 52..=54 | 85 | 86)
}

/// Pairs of atoms that are near enough to each other. The space is cut into cubes, so that each atom is
/// only compared to those around it.
fn bonds(atoms: &[Atom]) -> Vec<[u32; 2]> {
    let radius = |atom: &Atom| elements::covalent_radius(atom.number.max(0)).max(0.2);
    let largest = atoms.iter().filter(|a| a.number > 0).map(radius).fold(0., f32::max);
    let side = (largest * 2. * LONGER).max(1.);
    let cube = |at: Vec3| (at / side).floor().as_ivec3();
    let mut cubes: HashMap<_, Vec<u32>> = HashMap::new();
    for (index, atom) in atoms.iter().enumerate().filter(|(_, atom)| atom.number > 0) {
        cubes.entry(cube(atom.at)).or_default().push(index as u32);
    }
    // Metals only have bonds to each other if there is nothing else.
    let has_others = atoms.iter().any(|atom| atom.number > 1 && !is_metal(atom.number));
    let mut found = vec![];
    for (index, atom) in atoms.iter().enumerate().filter(|(_, atom)| atom.number > 0) {
        let middle = cube(atom.at);
        let before = found.len();
        for step in 0..27 {
            let near = middle + space_step(step);
            for &other in cubes.get(&near).into_iter().flatten().filter(|other| (**other as usize) < index) {
                let second = &atoms[other as usize];
                let distance = atom.at.distance(second.at);
                let is_near = distance <= (radius(atom) + radius(second)) * LONGER && distance > SHORTEST;
                if is_near && !(has_others && is_metal(atom.number) && is_metal(second.number)) {
                    found.push([other, index as u32]);
                }
            }
        }
        // Atoms that lie on each other would have bonds without end.
        found.truncate(before + 24);
    }
    found
}

fn space_step(index: i32) -> glam::IVec3 {
    glam::ivec3(index % 3 - 1, index / 3 % 3 - 1, index / 9 - 1)
}

/// The atoms, repeated along the edges of the cell, and also those on its far sides that are the same as on
/// the near ones.
fn atoms(structure: &Structure, times: usize) -> Vec<Atom> {
    let [a, b, c] = structure.cell_vectors.map(glam::DVec3::from);
    let origin = glam::DVec3::from(structure.cell_offset);
    let back = glam::DMat3::from_cols(a, b, c).inverse();
    let volume = a.cross(b).dot(c).abs();
    let is_crystal = structure.has_unit_cell && volume > 1e-6;
    let times = if is_crystal { times as i32 } else { 1 };
    let mut all = vec![];
    for (index, atom) in structure.atoms.iter().enumerate() {
        let at = glam::DVec3::from(atom.position());
        let kind = Atom {
            at: at.as_vec3(),
            number: atom.atomic_number,
            color: color(structure, index),
            radius: elements::covalent_radius(atom.atomic_number.max(0)),
        };
        if !is_crystal {
            all.push(kind);
            continue;
        }
        let part = back * (at - origin);
        let last = |edge: usize| {
            let copies = if structure.pbc[edge] { times } else { 1 };
            copies - 1 + (structure.pbc[edge] && part[edge].abs() < 1e-3) as i32
        };
        for i in 0..=last(0) {
            for j in 0..=last(1) {
                for k in 0..=last(2) {
                    let at = (at + a * i as f64 + b * j as f64 + c * k as f64).as_vec3();
                    all.push(Atom { at, ..kind });
                }
            }
        }
    }
    all
}

pub fn scene(structure: &Structure, style: Style, times: usize) -> Scene {
    let is_flat = structure.atoms.iter().all(|atom| (atom.z - structure.atoms[0].z).abs() < 0.5);
    let turn = if structure.has_unit_cell && !is_flat { Scene::from_above() } else { Quat::IDENTITY };
    let mut scene = Scene { turn, ..Default::default() };
    let times = if structure.atoms.len().saturating_mul(times.pow(3)) > MOST_ATOMS { 1 } else { times };
    let atoms = atoms(structure, times);
    let size = |atom: &Atom| match style {
        Style::BallsAndSticks => (atom.radius * 0.42).max(0.2),
        // About as large as atoms are to each other when they are not bonded.
        Style::Balls => atom.radius + 0.75,
        Style::Sticks => 0.14,
    };
    scene.balls = atoms.iter().map(|a| Ball { at: a.at, radius: size(a), color: a.color }).collect();
    if style != Style::Balls {
        let radius = if style == Style::Sticks { 0.14 } else { 0.09 };
        let stick = |[from, to]: [u32; 2]| {
            let (from, to) = (&atoms[from as usize], &atoms[to as usize]);
            Stick { from: from.at, to: to.at, radius, colors: [from.color, to.color] }
        };
        scene.sticks = bonds(&atoms).into_iter().map(stick).collect();
    }
    let mut corners = vec![];
    if structure.has_unit_cell {
        let edges = structure.cell_vectors.map(|v| glam::DVec3::from(v).as_vec3());
        let origin = glam::DVec3::from(structure.cell_offset).as_vec3();
        let corner = |x: usize, y: usize, z: usize| {
            origin + edges[0] * x as f32 + edges[1] * y as f32 + edges[2] * z as f32
        };
        const AXES: [Color; 3] = [[222, 64, 58], [58, 168, 74], [66, 110, 230]];
        for i in 0..4 {
            let (one, two) = (i & 1, i >> 1);
            for (axis, axis_color) in AXES.into_iter().enumerate() {
                let ends = [0, 1].map(|end| match axis {
                    0 => corner(end, one, two),
                    1 => corner(one, end, two),
                    _ => corner(one, two, end),
                });
                // Those from the origin tell which edge is which.
                let (color, width) = if i == 0 { (axis_color, 3.) } else { ([140, 144, 152], 1.3) };
                scene.lines.push(Line { from: ends[0], to: ends[1], color, width });
                corners.extend(ends);
            }
        }
    }
    let margin = scene.balls.iter().map(|ball| ball.radius).fold(0., f32::max);
    let places: Vec<Vec3> = scene.balls.iter().map(|ball| ball.at).chain(corners).collect();
    scene.fit(places.into_iter(), margin);
    // A few atoms alone need not fill the window.
    scene.reach = scene.reach.max(2.6);
    scene
}

/// What is said about a structure below its picture.
pub fn seen(structure: &Structure) -> Seen {
    let mut kinds: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (index, atom) in structure.atoms.iter().enumerate() {
        kinds.entry(&atom.symbol).or_insert((index, 0)).1 += 1;
    }
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    // As people write formulas: carbon and hydrogen first in molecules, otherwise as in the file.
    let has_carbon = kinds.iter().any(|(symbol, _)| *symbol == "C") && !structure.has_unit_cell;
    kinds.sort_by_key(|(symbol, (first, _))| match *symbol {
        "C" if has_carbon => (0, 0),
        "H" if has_carbon => (1, 0),
        _ => (2, *first),
    });
    let formula = kinds.iter().take(8).map(|(symbol, (_, count))| match count {
        1 => symbol.to_string(),
        count => format!("{symbol}{count}"),
    });
    let formula = formula.collect::<Vec<_>>().join(" ") + if kinds.len() > 8 { " …" } else { "" };
    let count = structure.atoms.len();
    let mut about = format!("{formula}, {count} {}", if count == 1 { "atom" } else { "atoms" });
    let mut note = structure.load_note.clone();
    let mut legend: Vec<_> =
        kinds.iter().map(|(symbol, (first, _))| (symbol.to_string(), color(structure, *first))).collect();
    legend.truncate(24);
    if structure.has_unit_cell {
        let [a, b, c] = structure.cell_vectors.map(glam::DVec3::from);
        let (la, lb, lc) = (a.length(), b.length(), c.length());
        about += &format!(", {la:.3} × {lb:.3} × {lc:.3} Å");
        let angle = |a: glam::DVec3, b: glam::DVec3| a.angle_between(b).to_degrees();
        let (alpha, beta, gamma) = (angle(b, c), angle(a, c), angle(a, b));
        let angles = format!("α {alpha:.1}°, β {beta:.1}°, γ {gamma:.1}°, {:.2} Å³", a.cross(b).dot(c).abs());
        let start = if note.is_empty() { "" } else { " " };
        note = format!("a red, b green, c blue. {angles}{start}{note}");
    }
    Seen { about, note, legend, scale: None, slider: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use space::vec3;

    use atomforge::AtomSite;

    fn salt() -> Structure {
        let corners = [[0., 0., 0.], [0.5, 0.5, 0.], [0.5, 0., 0.5], [0., 0.5, 0.5]];
        let at = |shift: f64| move |c: [f64; 3]| [(c[0] + shift) % 1. * 5.64, c[1] * 5.64, c[2] * 5.64];
        let sodium = corners.into_iter().map(at(0.)).map(|at| AtomSite::new("Na", at));
        let atoms = sodium.chain(corners.into_iter().map(at(0.5)).map(|at| AtomSite::new("Cl", at)));
        let cell_vectors = [[5.64, 0., 0.], [0., 5.64, 0.], [0., 0., 5.64]];
        Structure { atoms: atoms.collect(), has_unit_cell: true, cell_vectors, ..Default::default() }
    }

    #[test]
    fn a_crystal_is_complete_up_to_its_far_sides() {
        let scene = scene(&salt(), Style::BallsAndSticks, 1);
        // 3 × 3 × 3 places, and a bond between each and the next: 3 × 2 × 9.
        assert_eq!((scene.balls.len(), scene.sticks.len(), scene.lines.len()), (27, 54, 12));
        assert!((scene.center - vec3(2.82, 2.82, 2.82)).length() < 1e-4);
        let larger = super::scene(&salt(), Style::Balls, 2);
        assert_eq!((larger.balls.len(), larger.sticks.len()), (125, 0));
        let seen = seen(&salt());
        assert_eq!(seen.about, "Na4 Cl4, 8 atoms, 5.640 × 5.640 × 5.640 Å");
        assert!(seen.note.contains("90.0°") && seen.note.contains("179.41 Å³"), "{}", seen.note);
    }

    #[test]
    fn many_atoms_find_their_bonds_quickly() {
        let line = |i: i32| AtomSite::new("C", [i as f64 * 1.5, 0., 0.]);
        let structure = Structure { atoms: (0..200_000).map(line).collect(), ..Default::default() };
        assert_eq!(scene(&structure, Style::Sticks, 3).sticks.len(), 199_999);
        // All in one place.
        let structure = Structure { atoms: vec![line(0); 5000], ..Default::default() };
        assert_eq!(scene(&structure, Style::Sticks, 1).sticks.len(), 0);
    }
}
