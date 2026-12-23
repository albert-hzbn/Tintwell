//! CIF 1.1 / CIF 2 / magnetic CIF (the C++ readCif): data blocks, items and
//! loops; the first block with atom sites, its cell, its symmetry operations
//! (listed, or from the Hall symbol, H-M name or number via spglib's table)
//! and the symmetry images of each site.

mod symmetry;
mod syntax;

pub use symmetry::parse_symop;
use symmetry::{Site, expand_sites, hall_numbers_for, normalized_group_name};
use syntax::{Block, Loop, cif_number, parse};

use super::{AtomSite, Structure, elements};
use glam::{DMat3, DVec3};

use super::occupancy::resolve_partial_occupancy;
use super::spacegroups;

/// The element of a type symbol or label: Fe3+ and fe are Fe, CA2 is Ca,
/// OW1 is O, D and T are hydrogen.
fn cif_element(text: &str) -> i32 {
    let b = text.as_bytes();
    let letters = b.iter().take_while(|c| c.is_ascii_alphabetic()).count();
    if letters == 0 {
        return 0;
    }
    let first = (b[0] as char).to_ascii_uppercase();
    if letters >= 2 {
        let z = elements::atomic_number(&format!("{first}{}", (b[1] as char).to_ascii_lowercase()));
        if z > 0 {
            return z;
        }
    }
    if first == 'D' || first == 'T' {
        return 1;
    }
    elements::atomic_number(&first.to_string())
}

/// The cell of lengths and angles (degrees) with a along x and b in the xy plane.
pub fn cell_from_parameters(length: [f64; 3], angle: [f64; 3]) -> Option<DMat3> {
    let cosine = |degrees: f64| {
        if (degrees - 90.0).abs() < 1e-10 {
            0.0
        } else if (degrees - 60.0).abs() < 1e-10 {
            0.5
        } else if (degrees - 120.0).abs() < 1e-10 {
            -0.5
        } else {
            (degrees * std::f64::consts::PI / 180.0).cos()
        }
    };
    let (ca, cb, cg) = (cosine(angle[0]), cosine(angle[1]), cosine(angle[2]));
    let sg = (1.0 - cg * cg).sqrt();
    if sg < 1e-9 {
        return None;
    }
    let cy = (ca - cb * cg) / sg;
    let cz2 = 1.0 - cb * cb - cy * cy;
    if cz2 <= 1e-12 {
        return None;
    }
    Some(DMat3::from_cols(
        DVec3::new(length[0], 0.0, 0.0),
        DVec3::new(length[1] * cg, length[1] * sg, 0.0),
        DVec3::new(length[2] * cb, length[2] * cy, length[2] * cz2.sqrt()),
    ))
}

/// Ok(true) when read, Ok(false) when the file has no atom sites, Err on an
/// error. Sites with only Cartesian coordinates (_atom_site_Cartn_x, which
/// the C++ handed to Open Babel) are converted to fractional ones in the
/// CIF's standard orthogonal frame (a along x, b in the xy plane).
pub fn read(text: &str, structure: &mut Structure) -> Result<bool, String> {
    let blocks = parse(text);
    let sites_of = |b: &Block| {
        b.loop_with("_atom_site_fract_x").is_some() || b.loop_with("_atom_site_cartn_x").is_some()
    };
    let with_atoms: Vec<&Block> = blocks.iter().filter(|b| sites_of(b)).collect();
    let Some(&block) = with_atoms.first() else { return Ok(false) };
    let fail = |message: String| Err(format!("Invalid CIF: {message}"));
    let mut length = [0.0; 3];
    let mut angle = [90.0; 3];
    let length_tags = ["_cell_length_a", "_cell_length_b", "_cell_length_c"];
    let angle_tags = ["_cell_angle_alpha", "_cell_angle_beta", "_cell_angle_gamma"];
    for k in 0..3 {
        match cif_number(&block.item(length_tags[k])) {
            Some(v) if v > 0.0 => length[k] = v,
            _ => return fail(format!("the cell length {} is missing.", length_tags[k])),
        }
        let value = block.item(angle_tags[k]);
        if !value.is_empty() {
            match cif_number(&value) {
                Some(v) if v > 0.0 && v < 180.0 => angle[k] = v,
                _ => return fail(format!("{} is not an angle.", angle_tags[k])),
            }
        }
    }
    let Some(cell) = cell_from_parameters(length, angle) else {
        return fail("the cell angles do not make a cell.".into());
    };

    let cartesian = block.loop_with("_atom_site_fract_x").is_none();
    let l = block.loop_with(if cartesian { "_atom_site_cartn_x" } else { "_atom_site_fract_x" }).unwrap();
    let to_fractional = cell.inverse();
    let columns = l.tags.len();
    if l.values.len() % columns != 0 {
        return fail("the atom-site loop has an incomplete row.".into());
    }
    let label = l.column("_atom_site_label");
    let type_column = l.column("_atom_site_type_symbol");
    let axis = |k: &str| l.column(&format!("_atom_site_{}_{k}", if cartesian { "cartn" } else { "fract" }));
    let (fx, fy, fz) = (axis("x"), axis("y"), axis("z"));
    let occupancy_column = l.column("_atom_site_occupancy");
    let flag = l.column("_atom_site_calc_flag");
    if fy.is_none() || fz.is_none() {
        return fail(
            if cartesian {
                "the atom sites need Cartn_x, Cartn_y and Cartn_z."
            } else {
                "the atom sites need fract_x, fract_y and fract_z."
            }
            .into(),
        );
    }
    if label.is_none() && type_column.is_none() {
        return fail("the atom sites need a label or a type symbol.".into());
    }
    let mut sites = Vec::new();
    let (mut unplaced, mut empty) = (0usize, 0usize);
    let mut row = 0;
    while row < l.values.len() {
        let value = |c: Option<usize>| c.map_or(String::new(), |c| l.values[row + c].clone());
        let name = if value(label).is_empty() { value(type_column) } else { value(label) };
        if value(flag) == "dum" {
            row += columns;
            continue;
        }
        let (Some(x), Some(y), Some(z)) =
            (cif_number(&value(fx)), cif_number(&value(fy)), cif_number(&value(fz)))
        else {
            unplaced += 1;
            row += columns;
            continue;
        };
        let mut z_number = cif_element(&value(type_column));
        if z_number == 0 {
            z_number = cif_element(&value(label));
        }
        if z_number == 0 {
            return fail(format!("the element of atom site '{name}' is unknown."));
        }
        let mut occupancy = 1.0;
        if let Some(o) = cif_number(&value(occupancy_column)) {
            if o <= 0.0 {
                empty += 1;
                row += columns;
                continue;
            }
            occupancy = o;
        }
        let fractional = if cartesian { to_fractional * DVec3::new(x, y, z) } else { DVec3::new(x, y, z) };
        sites.push(Site { atomic_number: z_number, fractional, occupancy });
        row += columns;
    }

    let mut operations: Vec<(DMat3, DVec3)> = Vec::new();
    let mut symops = block.loop_with("_space_group_symop_operation_xyz");
    let mut symop_tag = "_space_group_symop_operation_xyz";
    if symops.is_none() {
        symops = block.loop_with("_symmetry_equiv_pos_as_xyz");
        symop_tag = "_symmetry_equiv_pos_as_xyz";
    }
    let column_values = |source: Option<&Loop>, tag: &str| -> Vec<String> {
        let mut v = Vec::new();
        if let Some(s) = source {
            let mut r = s.column(tag).unwrap();
            while r < s.values.len() {
                v.push(s.values[r].clone());
                r += s.tags.len();
            }
        }
        v
    };
    let spatial = |op: &str| -> String {
        if op.matches(',').count() == 3 { op[..op.rfind(',').unwrap()].to_string() } else { op.to_string() }
    };
    let magnetic = column_values(
        block.loop_with("_space_group_symop_magn_operation_xyz"),
        "_space_group_symop_magn_operation_xyz",
    );
    let mut centerings = column_values(
        block.loop_with("_space_group_symop_magn_centering_xyz"),
        "_space_group_symop_magn_centering_xyz",
    );
    let mut symop_texts: Vec<String> = Vec::new();
    if !magnetic.is_empty() {
        if centerings.is_empty() {
            centerings.push("x,y,z".into());
        }
        for centering in &centerings {
            let Some((sr, st)) = parse_symop(&spatial(centering)) else {
                return fail(format!("cannot read the centering '{centering}'."));
            };
            for op in &magnetic {
                let Some((br, bt)) = parse_symop(&spatial(op)) else {
                    return fail(format!("cannot read the symmetry operation '{op}'."));
                };
                operations.push((sr * br, sr * bt + st));
            }
        }
    } else if let Some(s) = symops {
        symop_texts = column_values(Some(s), symop_tag);
    } else {
        let single = if let Some(v) = block.items.get("_space_group_symop_operation_xyz") {
            v.clone()
        } else {
            block.item("_symmetry_equiv_pos_as_xyz")
        };
        if !single.is_empty() {
            symop_texts.push(single);
        }
    }
    if magnetic.is_empty() {
        for symop in &symop_texts {
            let Some(op) = parse_symop(symop) else {
                return fail(format!("cannot read the symmetry operation '{symop}'."));
            };
            operations.push(op);
        }
    }
    let mut note = String::new();
    if operations.is_empty() {
        let mut hall = block.item("_space_group_name_hall");
        if hall.is_empty() {
            hall = block.item("_symmetry_space_group_name_hall");
        }
        let mut hm = block.item("_space_group_name_h-m_alt");
        if hm.is_empty() {
            hm = block.item("_symmetry_space_group_name_h-m");
        }
        let mut number_text = block.item("_space_group_it_number");
        if number_text.is_empty() {
            number_text = block.item("_symmetry_int_tables_number");
        }
        let number = cif_number(&number_text).map_or(0, |v| v as i32);
        let named = !hall.is_empty() || (!hm.is_empty() && hm != "?") || number > 1;
        if named {
            let mut choice = String::new();
            let halls = hall_numbers_for(
                if hall == "?" { "" } else { &hall },
                if hm == "?" { "" } else { &hm },
                number,
                &mut choice,
            );
            if halls.is_empty() {
                let shown = if !hm.is_empty() {
                    hm.clone()
                } else if !hall.is_empty() {
                    hall.clone()
                } else {
                    number_text.clone()
                };
                return fail(format!(
                    "the space group '{shown}' is not recognised; list its symmetry operations (_space_group_symop_operation_xyz)."
                ));
            }
            let choice_of = |h: i32| normalized_group_name(&spacegroups::of_hall(h).choice);
            let with_choice =
                |wanted: &str| halls.iter().copied().find(|&h| choice_of(h) == wanted).unwrap_or(0);
            let mut hall_number = halls[0];
            if halls.len() > 1 && with_choice("h") != 0 && with_choice("r") != 0 {
                hall_number =
                    if (angle[2] - 120.0).abs() < 0.5 && (length[0] - length[1]).abs() < 1e-3 * length[0] {
                        with_choice("h")
                    } else {
                        with_choice("r")
                    };
            } else if halls.len() > 1 && with_choice("1") != 0 && with_choice("2") != 0 {
                let one =
                    expand_sites(&sites, &spacegroups::of_hall(with_choice("1")).operations, &cell).len();
                let two =
                    expand_sites(&sites, &spacegroups::of_hall(with_choice("2")).operations, &cell).len();
                hall_number = if one < two { with_choice("1") } else { with_choice("2") };
                if one == two {
                    note = "The file does not say which origin choice its space group uses; origin choice 2 is assumed.".into();
                }
            }
            operations = spacegroups::of_hall(hall_number).operations.clone();
        }
    }
    if operations.is_empty() {
        operations.push((DMat3::IDENTITY, DVec3::ZERO));
    }
    let atoms = expand_sites(&sites, &operations, &cell);
    if atoms.len() > 5_000_000 {
        return fail("it has more than 5000000 atoms.".into());
    }
    let mut occupancies = Vec::with_capacity(atoms.len());
    for (fractional, index) in &atoms {
        let z = sites[*index].atomic_number;
        let mut site = AtomSite::new(elements::symbol(z), (cell * *fractional).to_array());
        site.atomic_number = z;
        structure.atoms.push(site);
        occupancies.push(sites[*index].occupancy);
    }
    structure.has_unit_cell = true;
    for r in 0..3 {
        structure.cell_vectors[r] = cell.col(r).to_array();
    }
    resolve_partial_occupancy(structure, &occupancies);
    let mut add = |more: String| {
        if !note.is_empty() {
            note.push(' ');
        }
        note.push_str(&more);
    };
    if !structure.load_note.is_empty() {
        add(structure.load_note.clone());
    }
    if unplaced > 0 {
        add(format!(
            "{unplaced}{} no coordinates and {} left out.",
            if unplaced == 1 { " atom site has" } else { " atom sites have" },
            if unplaced == 1 { "is" } else { "are" }
        ));
    }
    if empty > 0 {
        add(format!(
            "{empty}{} occupancy 0 and {} left out.",
            if empty == 1 { " atom site has" } else { " atom sites have" },
            if empty == 1 { "is" } else { "are" }
        ));
    }
    if with_atoms.len() > 1 {
        add(format!(
            "The file holds {} structures; the first, '{}', is opened.",
            with_atoms.len(),
            block.name
        ));
    }
    structure.load_note = note;
    Ok(true)
}

#[cfg(test)]
mod cartesian_tests {
    use super::*;

    #[test]
    fn cartesian_sites_match_fractional_ones() {
        let head = "data_x\n_cell_length_a 4\n_cell_length_b 5\n_cell_length_c 6\n_cell_angle_alpha 90\n_cell_angle_beta 90\n_cell_angle_gamma 120\n";
        let fractional = format!(
            "{head}loop_\n_atom_site_label\n_atom_site_fract_x\n_atom_site_fract_y\n_atom_site_fract_z\nCu 0.25 0.5 0.1\nO 0 0 0.5\n"
        );
        let (mut a, mut b) = (Structure::default(), Structure::default());
        assert!(read(&fractional, &mut a).unwrap());
        // The same sites in Cartesian coordinates of the standard frame.
        let cell = cell_from_parameters([4.0, 5.0, 6.0], [90.0, 90.0, 120.0]).unwrap();
        let p = cell * DVec3::new(0.25, 0.5, 0.1);
        let q = cell * DVec3::new(0.0, 0.0, 0.5);
        let cartesian = format!(
            "{head}loop_\n_atom_site_label\n_atom_site_Cartn_x\n_atom_site_Cartn_y\n_atom_site_Cartn_z\nCu {} {} {}\nO {} {} {}\n",
            p.x, p.y, p.z, q.x, q.y, q.z
        );
        assert!(read(&cartesian, &mut b).unwrap());
        assert_eq!(a.atoms.len(), b.atoms.len());
        for (x, y) in a.atoms.iter().zip(&b.atoms) {
            assert_eq!(x.atomic_number, y.atomic_number);
            assert!((x.x - y.x).abs() < 1e-9 && (x.y - y.y).abs() < 1e-9 && (x.z - y.z).abs() < 1e-9);
        }
    }
}
