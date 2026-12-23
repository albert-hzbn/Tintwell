//! What the structure in the POSCAR says about the calculation, and its reciprocal lattice.

use std::f64::consts::TAU;

use atomforge::{Structure, poscar};
use glam::{DMat3, DVec3};

/// The kinds of atoms in the order of the POSCAR, which the POTCAR has to have too.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    pub symbol: String,
    pub number: i32,
    pub count: usize,
}

#[derive(Clone, Debug)]
pub struct Crystal {
    pub kinds: Vec<Kind>,
    /// The edges of the cell, in Å.
    pub edges: [DVec3; 3],
    /// The edges of the reciprocal cell, with 2π.
    pub reciprocal: [DVec3; 3],
    /// How much empty space there is along each edge, in Å.
    pub gaps: [f64; 3],
    /// Whether this only stands in for a POSCAR that is missing.
    pub is_example: bool,
}

/// What a POTCAR says about each kind of atom.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Potential {
    pub symbol: String,
    /// The energy cutoff that it needs, in eV.
    pub cutoff: f64,
    pub electrons: f64,
}

pub fn potentials(potcar: &str) -> Vec<Potential> {
    let mut all: Vec<Potential> = vec![];
    for line in potcar.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("VRHFIN") {
            let symbol = rest.trim_start_matches([' ', '=']).split(':').next().unwrap_or_default().trim();
            all.push(Potential { symbol: symbol.to_owned(), ..Default::default() });
        }
        let value = |name: &str| -> Option<f64> {
            let rest = line.split(name).nth(1)?.trim_start_matches([' ', '=']);
            rest.split([' ', ';']).next()?.parse().ok()
        };
        let Some(last) = all.last_mut() else { continue };
        if line.starts_with("ENMAX") {
            last.cutoff = value("ENMAX").unwrap_or(0.);
        } else if line.starts_with("POMASS") {
            last.electrons = value("ZVAL").unwrap_or(0.);
        }
    }
    all
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lattice {
    Cubic,
    FaceCentered,
    BodyCentered,
    Hexagonal,
    Tetragonal,
    Orthorhombic,
    Other,
}

/// A corner or another special place of the Brillouin zone, in parts of the reciprocal edges.
pub type Special = (&'static str, [f64; 3]);

impl Crystal {
    /// Silicon with two atoms, to show something if there is no POSCAR.
    pub fn example() -> Crystal {
        let half = 5.43 / 2.;
        let edges = [DVec3::new(0., half, half), DVec3::new(half, 0., half), DVec3::new(half, half, 0.)];
        let kind = Kind { symbol: "Si".into(), number: 14, count: 2 };
        Crystal { kinds: vec![kind], edges, reciprocal: reciprocal(edges), gaps: [0.; 3], is_example: true }
    }

    pub fn read(text: &str) -> Result<Crystal, String> {
        let mut structure = Structure::default();
        poscar::read(text, &mut structure)?;
        let mut kinds: Vec<Kind> = vec![];
        for atom in &structure.atoms {
            match kinds.last_mut().filter(|kind| kind.symbol == atom.symbol) {
                Some(kind) => kind.count += 1,
                None => {
                    kinds.push(Kind { symbol: atom.symbol.clone(), number: atom.atomic_number, count: 1 });
                }
            }
        }
        let edges = structure.cell_vectors.map(DVec3::from);
        if kinds.is_empty() {
            return Err("POSCAR has no atoms".into());
        }
        let reciprocal = reciprocal(edges);
        if !reciprocal.iter().all(|edge| edge.is_finite() && edge.length() > 1e-6) {
            return Err("the cell in POSCAR is flat".into());
        }
        let gaps = std::array::from_fn(|axis| {
            let along = |position: [f64; 3]| DVec3::from(position).dot(reciprocal[axis]) / TAU;
            let mut places: Vec<f64> =
                structure.atoms.iter().map(|atom| along(atom.position()).rem_euclid(1.)).collect();
            places.sort_by(f64::total_cmp);
            // Also from the last one to the first in the next cell.
            let around = places[0] + 1. - places[places.len() - 1];
            let widest = places.windows(2).map(|pair| pair[1] - pair[0]).fold(around, f64::max);
            widest * TAU / reciprocal[axis].length()
        });
        Ok(Crystal { kinds, edges, reciprocal, gaps, is_example: false })
    }

    pub fn atoms(&self) -> usize {
        self.kinds.iter().map(|kind| kind.count).sum()
    }

    pub fn volume(&self) -> f64 {
        self.edges[0].cross(self.edges[1]).dot(self.edges[2]).abs()
    }

    pub fn formula(&self) -> String {
        let name = |kind: &Kind| match kind.count {
            1 => kind.symbol.clone(),
            count => format!("{}{count}", kind.symbol),
        };
        self.kinds.iter().map(name).collect()
    }

    /// Whether all atoms are metals. Together they are then one too, almost always.
    pub fn is_metal(&self) -> bool {
        !self.is_example && self.kinds.iter().all(|kind| is_metal(kind.number))
    }

    pub fn may_be_magnetic(&self) -> bool {
        self.kinds.iter().any(|kind| usual_moment(kind.number) > 1.)
    }

    /// The kind of lattice, as far as the edges and angles tell it.
    pub fn lattice(&self) -> Lattice {
        let [a, b, c] = self.edges;
        let near = |x: f64, y: f64| (x - y).abs() < 0.01 * x.abs().max(y.abs()).max(1e-6);
        let (la, lb, lc) = (a.length(), b.length(), c.length());
        let angle = |x: DVec3, y: DVec3| x.angle_between(y).to_degrees();
        let (alpha, beta, gamma) = (angle(b, c), angle(a, c), angle(a, b));
        let is = |x: f64, y: f64| (x - y).abs() < 0.3;
        let same = |to: f64| is(alpha, to) && is(beta, to) && is(gamma, to);
        let (is_flat, is_cube) = (near(la, lb), near(la, lb) && near(lb, lc));
        if is_cube && same(90.) {
            Lattice::Cubic
        } else if is_cube && same(60.) {
            Lattice::FaceCentered
        } else if is_cube && same(109.471) {
            Lattice::BodyCentered
        } else if is_flat && is(alpha, 90.) && is(beta, 90.) && (is(gamma, 120.) || is(gamma, 60.)) {
            Lattice::Hexagonal
        } else if is_flat && same(90.) {
            Lattice::Tetragonal
        } else if same(90.) {
            Lattice::Orthorhombic
        } else {
            Lattice::Other
        }
    }

    /// The usual way through the Brillouin zone for the bands. Each row is connected.
    pub fn path(&self) -> Vec<Vec<Special>> {
        const G: Special = ("Γ", [0., 0., 0.]);
        let third = 1. / 3.;
        match self.lattice() {
            Lattice::Cubic => {
                let (x, m, r) = (("X", [0., 0.5, 0.]), ("M", [0.5, 0.5, 0.]), ("R", [0.5, 0.5, 0.5]));
                vec![vec![G, x, m, G, r, x], vec![m, r]]
            }
            Lattice::FaceCentered => {
                let (x, w) = (("X", [0.5, 0., 0.5]), ("W", [0.5, 0.25, 0.75]));
                let (k, l) = (("K", [0.375, 0.375, 0.75]), ("L", [0.5, 0.5, 0.5]));
                vec![vec![G, x, w, k, G, l, w]]
            }
            Lattice::BodyCentered => {
                let (h, n) = (("H", [0.5, -0.5, 0.5]), ("N", [0., 0., 0.5]));
                let p = ("P", [0.25, 0.25, 0.25]);
                vec![vec![G, h, n, G, p, h], vec![p, n]]
            }
            Lattice::Hexagonal => {
                let is_wide = self.edges[0].dot(self.edges[1]) < 0.;
                let corner = if is_wide { [third, third] } else { [2. * third, third] };
                let (m, k) = (("M", [0.5, 0., 0.]), ("K", [corner[0], corner[1], 0.]));
                let (a, l) = (("A", [0., 0., 0.5]), ("L", [0.5, 0., 0.5]));
                let h = ("H", [corner[0], corner[1], 0.5]);
                // A single layer has no third direction.
                if self.is_empty_along(2) {
                    return vec![vec![G, m, k, G]];
                }
                vec![vec![G, m, k, G, a, l, h, a]]
            }
            Lattice::Tetragonal => {
                let (x, m) = (("X", [0., 0.5, 0.]), ("M", [0.5, 0.5, 0.]));
                let (z, r) = (("Z", [0., 0., 0.5]), ("R", [0., 0.5, 0.5]));
                vec![vec![G, x, m, G, z, r, ("A", [0.5, 0.5, 0.5]), z]]
            }
            Lattice::Orthorhombic => {
                let (x, s) = (("X", [0.5, 0., 0.]), ("S", [0.5, 0.5, 0.]));
                let (y, z) = (("Y", [0., 0.5, 0.]), ("Z", [0., 0., 0.5]));
                let (u, r) = (("U", [0.5, 0., 0.5]), ("R", [0.5, 0.5, 0.5]));
                vec![vec![G, x, s, y, G, z, u, r, ("T", [0., 0.5, 0.5]), z]]
            }
            Lattice::Other => {
                let middle = |name, at| (name, at);
                vec![
                    vec![middle("X", [0.5, 0., 0.]), G, middle("Y", [0., 0.5, 0.])],
                    vec![middle("Z", [0., 0., 0.5]), G, middle("R", [0.5, 0.5, 0.5])],
                ]
            }
        }
    }

    /// A place given in parts of the reciprocal edges.
    pub fn k(&self, part: [f64; 3]) -> DVec3 {
        (0..3).map(|i| self.reciprocal[i] * part[i]).sum()
    }

    /// The edges of the Brillouin zone: all places that are nearer to the origin than to any other point of
    /// the reciprocal lattice.
    pub fn zone(&self) -> Vec<[DVec3; 2]> {
        let mut planes = vec![];
        for i in -2..=2 {
            for j in -2..=2 {
                for k in -2..=2 {
                    if (i, j, k) != (0, 0, 0) {
                        planes.push(self.k([i as f64, j as f64, k as f64]) / 2.);
                    }
                }
            }
        }
        planes.sort_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
        let size = planes.last().map_or(1., |plane| plane.length()) * 4.;
        let mut edges: Vec<[DVec3; 2]> = vec![];
        for (index, plane) in planes.iter().enumerate() {
            // A large square in this plane, of which the others cut off what is behind them.
            let (one, two) = plane.normalize().any_orthonormal_pair();
            let corner = |x: f64, y: f64| *plane + one * x * size + two * y * size;
            let mut face = vec![corner(-1., -1.), corner(1., -1.), corner(1., 1.), corner(-1., 1.)];
            for (_, other) in planes.iter().enumerate().filter(|(other, _)| *other != index) {
                let limit = other.length_squared() * (1. + 1e-9);
                let mut left = vec![];
                for (at, from) in face.iter().enumerate() {
                    let to = face[(at + 1) % face.len()];
                    let (a, b) = (from.dot(*other) - limit, to.dot(*other) - limit);
                    if a <= 0. {
                        left.push(*from);
                    }
                    if (a < 0. && b > 0.) || (a > 0. && b < 0.) {
                        left.push(*from + (to - *from) * (a / (a - b)));
                    }
                }
                face = left;
            }
            let tiny = planes[0].length() * 1e-4;
            for (at, from) in face.iter().enumerate() {
                let to = face[(at + 1) % face.len()];
                let is_known = edges.iter().any(|[a, b]| {
                    (a.distance(*from) < tiny && b.distance(to) < tiny)
                        || (a.distance(to) < tiny && b.distance(*from) < tiny)
                });
                if from.distance(to) > tiny && !is_known {
                    edges.push([*from, to]);
                }
            }
        }
        edges
    }

    /// The same place in the Brillouin zone, that is as near to the origin as it can be.
    pub fn in_zone(&self, place: DVec3) -> DVec3 {
        let mut best = place;
        for _ in 0..3 {
            for index in 0..27 {
                let part = [index % 3, index / 3 % 3, index / 9].map(|v| v as f64 - 1.);
                let other = best + self.k(part);
                if other.length_squared() < best.length_squared() - 1e-9 {
                    best = other;
                }
            }
        }
        best
    }

    /// Whether slabs or molecules are so far apart in this direction that nothing goes on between them.
    pub fn is_empty_along(&self, axis: usize) -> bool {
        self.gaps[axis] > 7.
    }

    /// How many k-points each direction needs so that they are no further apart than this, in 1/Å.
    pub fn grid(&self, spacing: f64) -> [usize; 3] {
        std::array::from_fn(|axis| match self.is_empty_along(axis) {
            true => 1,
            false => (self.reciprocal[axis].length() / spacing - 1e-6).ceil().clamp(1., 60.) as usize,
        })
    }
}

fn reciprocal([a, b, c]: [DVec3; 3]) -> [DVec3; 3] {
    let back = DMat3::from_cols(a, b, c).inverse().transpose();
    [back.x_axis * TAU, back.y_axis * TAU, back.z_axis * TAU]
}

pub fn is_metal(number: i32) -> bool {
    !matches!(number, 0..=2 | 5..=10 | 14..=18 | 32..=36 | 51..=54 | 85 | 86)
}

/// A moment to start with that is large enough to find the magnetic state, in Bohr magnetons.
pub fn usual_moment(number: i32) -> f64 {
    match number {
        23..=28 => 5.,
        58..=70 => 7.,
        _ => 0.6,
    }
}

/// Whether PBE often makes the electrons of its d or f shell too free: 2 for d, 3 for f.
pub fn tight_shell(number: i32) -> Option<i32> {
    match number {
        22..=29 | 41 | 42 | 73 | 74 => Some(2),
        58..=71 | 90..=103 => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(edges: [[f64; 3]; 3]) -> Crystal {
        let edges = edges.map(DVec3::from);
        Crystal { edges, reciprocal: reciprocal(edges), ..Crystal::example() }
    }

    #[test]
    fn zones_have_the_right_shape() {
        // A truncated octahedron, a rhombic dodecahedron, a hexagonal prism and a cube.
        let root = 3f64.sqrt() / 2.;
        for (edges, lattice, count) in [
            ([[0., 1., 1.], [1., 0., 1.], [1., 1., 0.]], Lattice::FaceCentered, 36),
            ([[-1., 1., 1.], [1., -1., 1.], [1., 1., -1.]], Lattice::BodyCentered, 24),
            ([[1., 0., 0.], [-0.5, root, 0.], [0., 0., 1.6]], Lattice::Hexagonal, 18),
            ([[1., 0., 0.], [0.5, root, 0.], [0., 0., 1.6]], Lattice::Hexagonal, 18),
            ([[2., 0., 0.], [0., 2., 0.], [0., 0., 2.]], Lattice::Cubic, 12),
            ([[2., 0., 0.], [0., 2., 0.], [0., 0., 3.]], Lattice::Tetragonal, 12),
        ] {
            let crystal = cell(edges);
            assert_eq!((crystal.lattice(), crystal.zone().len()), (lattice, count), "{edges:?}");
            // Special places are on the surface or inside, and corners are corners.
            let corners: Vec<_> = crystal.zone().into_iter().flatten().collect();
            for (name, part) in crystal.path().into_iter().flatten() {
                let place = crystal.k(part);
                let inside = crystal.in_zone(place);
                assert!((inside.length() - place.length()).abs() < 1e-6, "{name} of {lattice:?} is outside");
                if ["W", "K", "P", "R", "A", "H"].contains(&name) && count > 12 && name != "A" {
                    let near = corners.iter().map(|corner| corner.distance(inside)).fold(9., f64::min);
                    let is_edge = name == "K" && lattice == Lattice::FaceCentered
                        || (name == "K" && lattice == Lattice::Hexagonal);
                    assert!(near < 1e-6 || is_edge, "{name} of {lattice:?} is no corner");
                }
            }
        }
    }

    #[test]
    fn a_poscar_and_a_potcar_say_what_there_is() {
        let text = "FeO\n4.3\n0 .5 .5\n.5 0 .5\n.5 .5 0\nFe O\n1 1\nDirect\n0 0 0\n.5 .5 .5\n";
        let crystal = Crystal::read(text).unwrap();
        assert_eq!((crystal.formula().as_str(), crystal.atoms()), ("FeO", 2));
        assert!(crystal.may_be_magnetic() && !crystal.is_metal());
        // 2π √3 / 4.3 for each edge.
        assert_eq!(crystal.grid(0.25), [11; 3]);
        let potcar = "  PAW_PBE Fe 06Sep2000\n   VRHFIN =Fe:  d7 s1\n   ENMAX  =  267.882; ENMIN  =  200.911 eV\n   POMASS =   55.847; ZVAL   =    8.000    mass and valenz\n  PAW_PBE O\n   VRHFIN =O: s2p4\n   ENMAX  =  400.000; ENMIN  =  300.000 eV\n   POMASS =   16.000; ZVAL   =    6.000    mass and valenz\n";
        let all = potentials(potcar);
        assert_eq!(all[0], Potential { symbol: "Fe".into(), cutoff: 267.882, electrons: 8. });
        assert_eq!((all.len(), all[1].cutoff), (2, 400.));
    }
}
