//! Symmetry: operations, space groups, and the atoms that follow from them.

use glam::{DMat3, DVec3};

use super::syntax::is_space;
use crate::spacegroups;

/// A symmetry operation such as "-x+1/2, y, z" or "1/2+x,-y,z+0.5".
pub fn parse_symop(text: &str) -> Option<(DMat3, DVec3)> {
    let s: Vec<u8> = text
        .bytes()
        .filter(|&c| !is_space(c) && c != b'\'' && c != b'"')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let st = String::from_utf8_lossy(&s).to_string();
    let mut m = [[0.0f64; 3]; 3]; // m[row][column]
    let mut t = [0.0f64; 3];
    let mut row = 0usize;
    let mut i = 0usize;
    while i <= s.len() {
        if i == s.len() || s[i] == b',' {
            row += 1;
            i += 1;
            if row > 3 {
                return None;
            }
            continue;
        }
        if row > 2 {
            return None;
        }
        let mut sign = 1.0;
        while i < s.len() && (s[i] == b'+' || s[i] == b'-') {
            if s[i] == b'-' {
                sign = -sign;
            }
            i += 1;
        }
        if i >= s.len() {
            return None;
        }
        if (b'x'..=b'z').contains(&s[i]) {
            m[row][(s[i] - b'x') as usize] += sign;
            i += 1;
            continue;
        }
        if !s[i].is_ascii_digit() && s[i] != b'.' {
            return None;
        }
        let (mut value, used) = crate::format::parse_prefix_f64(&st[i..]).unwrap_or((0.0, 0));
        i += used;
        if i < s.len() && s[i] == b'/' {
            i += 1;
            let (denominator, used) = crate::format::parse_prefix_f64(&st[i..]).unwrap_or((0.0, 0));
            if used == 0 || denominator == 0.0 {
                return None;
            }
            i += used;
            value /= denominator;
        }
        if i < s.len() && s[i] == b'*' {
            i += 1;
        }
        if i < s.len() && (b'x'..=b'z').contains(&s[i]) {
            m[row][(s[i] - b'x') as usize] += sign * value;
            i += 1;
        } else {
            t[row] += sign * value;
        }
    }
    if row != 3 {
        return None;
    }
    let rotation = DMat3::from_cols(
        DVec3::new(m[0][0], m[1][0], m[2][0]),
        DVec3::new(m[0][1], m[1][1], m[2][1]),
        DVec3::new(m[0][2], m[1][2], m[2][2]),
    );
    Some((rotation, DVec3::from(t)))
}

pub(super) fn normalized_group_name(name: &str) -> String {
    name.chars()
        .filter(|c| !crate::text::is_space(*c) && *c != '_' && *c != '\'' && *c != '"')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Hall numbers for a Hall symbol, H-M name or number, and the requested setting.
pub(super) fn hall_numbers_for(hall_symbol: &str, hm_in: &str, number: i32, choice: &mut String) -> Vec<i32> {
    let types = spacegroups::types();
    if !hall_symbol.is_empty() {
        let wanted = normalized_group_name(hall_symbol);
        if let Some(t) = types.iter().find(|t| normalized_group_name(&t.hall_symbol) == wanted) {
            return vec![t.hall_number];
        }
    }
    let mut found = Vec::new();
    if !hm_in.is_empty() {
        let mut hm = hm_in.to_string();
        if let Some(colon) = hm.find(':') {
            *choice = normalized_group_name(&hm[colon + 1..]);
            hm.truncate(colon);
        } else {
            let trimmed = hm.trim_end_matches(|c: char| crate::text::is_space(c)).to_string();
            if let Some(space) = trimmed.rfind([' ', '\t']) {
                let last = trimmed.as_bytes()[trimmed.len() - 1];
                if trimmed.len() == space + 2 && b"ZSHR".contains(&last) {
                    *choice = (last as char).to_ascii_lowercase().to_string();
                    hm = trimmed[..space].to_string();
                }
            }
        }
        if choice == "z" {
            *choice = "2".into();
        }
        if choice == "s" {
            *choice = "1".into();
        }
        let wanted = normalized_group_name(&hm);
        for t in types {
            let mut names = vec![t.international_short.clone(), t.international_full.clone()];
            {
                let axes: Vec<&str> = t.international_full.split_whitespace().collect();
                let kept: Vec<&str> = axes.into_iter().filter(|a| *a != "1").collect();
                if kept.len() > 1 {
                    names.push(kept.iter().map(|a| format!("{a} ")).collect());
                }
            }
            let mut full = t.international.clone();
            while let Some(at) = full.find('=') {
                names.push(full[..at].to_string());
                full = full[at + 1..].to_string();
            }
            names.push(full);
            if names.iter().any(|n| normalized_group_name(n) == wanted) {
                found.push(t.hall_number);
            }
        }
    }
    if found.is_empty() && (1..=230).contains(&number) {
        found = types.iter().filter(|t| t.number == number).map(|t| t.hall_number).collect();
    }
    if !choice.is_empty() {
        let chosen: Vec<i32> = found
            .iter()
            .copied()
            .filter(|&h| normalized_group_name(&spacegroups::of_hall(h).choice) == *choice)
            .collect();
        if !chosen.is_empty() {
            found = chosen;
        }
    }
    found
}

pub(super) struct Site {
    pub(super) atomic_number: i32,
    pub(super) fractional: DVec3,
    pub(super) occupancy: f64,
}

fn floor3(v: DVec3) -> DVec3 {
    DVec3::new(v.x.floor(), v.y.floor(), v.z.floor())
}

fn round3(v: DVec3) -> DVec3 {
    // glm::round rounds halves away from zero, as f64::round.
    DVec3::new(v.x.round(), v.y.round(), v.z.round())
}

/// Every symmetry image of each site in the cell; images of one site within
/// 0.1 A of each other are one atom at their mean position.
pub(super) fn expand_sites(
    sites: &[Site],
    operations: &[(DMat3, DVec3)],
    cell: &DMat3,
) -> Vec<(DVec3, usize)> {
    let mut atoms = Vec::new();
    for (index, site) in sites.iter().enumerate() {
        struct Image {
            base: DVec3,
            sum: DVec3,
            count: i32,
        }
        let mut images: Vec<Image> = Vec::new();
        for (rotation, translation) in operations {
            let mut f = *rotation * site.fractional + *translation;
            f -= floor3(f);
            let mut merged = false;
            for image in images.iter_mut() {
                let mut d = f - image.base;
                d -= round3(d);
                if (*cell * d).length() < 0.1 {
                    image.sum += d;
                    image.count += 1;
                    merged = true;
                    break;
                }
            }
            if !merged {
                images.push(Image { base: f, sum: DVec3::ZERO, count: 1 });
            }
        }
        for image in images {
            let mut f = image.base + image.sum / image.count as f64;
            f -= floor3(f);
            atoms.push((f, index));
        }
    }
    atoms
}
