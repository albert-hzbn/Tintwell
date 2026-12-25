//! The card with the k-points.

use calculation::{crystal::Crystal, points::Points};

use crate::input::Input;

pub fn read(input: &Input, crystal: &Crystal) -> Points {
    let only_one = Points::Grid { has_gamma: true, counts: [1; 3], shift: [0.; 3] };
    let Some((option, rows)) = input.rows("K_POINTS") else { return only_one };
    let numbers = |index: usize| -> Vec<f64> {
        let row = rows.get(index).map_or("", String::as_str);
        row.split_whitespace().map_while(|word| word.parse().ok()).collect()
    };
    match option {
        "gamma" => only_one,
        "automatic" => match numbers(0)[..] {
            [a, b, c, ref shift @ ..] if [a, b, c].iter().all(|n| (1. ..=1000.).contains(n)) => {
                let shift = std::array::from_fn(|i| shift.get(i).copied().unwrap_or(0.) / 2.);
                Points::Grid { has_gamma: true, counts: [a, b, c].map(|n| n as usize), shift }
            }
            _ => Points::Other,
        },
        "crystal_b" => {
            let count = numbers(1).get(3).copied().unwrap_or(0.);
            let lines = Points::Lines { count: count.clamp(1., 10_000.) as usize };
            let same = |(index, wanted): (usize, &String)| {
                let wanted: Vec<f64> = words(wanted);
                let now = numbers(index);
                now.len() == wanted.len() && now.iter().zip(&wanted).all(|(a, b)| (a - b).abs() < 1e-4)
            };
            let wanted = write(&lines, crystal).map(|(_, rows)| rows).unwrap_or_default();
            let is_ours = wanted.len() == rows.len() && wanted.iter().enumerate().all(same);
            if is_ours { lines } else { Points::Other }
        }
        _ => Points::Other,
    }
}

fn words(row: &str) -> Vec<f64> {
    row.split_whitespace().map_while(|word| word.parse().ok()).collect()
}

/// The option and the rows.
pub fn write(points: &Points, crystal: &Crystal) -> Option<(&'static str, Vec<String>)> {
    match points {
        // Half the time and memory, as orbitals have no imaginary part there.
        Points::Grid { counts: [1, 1, 1], shift, .. } if *shift == [0.; 3] => Some(("gamma", vec![])),
        Points::Grid { counts: [a, b, c], shift, .. } => {
            let [x, y, z] = shift.map(|shift| (shift > 0.) as u8);
            Some(("automatic", vec![format!("{a} {b} {c}  {x} {y} {z}")]))
        }
        Points::Lines { count } => {
            let path = crystal.path();
            let mut rows = vec![path.iter().map(Vec::len).sum::<usize>().to_string()];
            for row in &path {
                for (index, (name, [x, y, z])) in row.iter().enumerate() {
                    // One step leads from the end of a row to the start of the next.
                    let steps = if index + 1 < row.len() { *count } else { 1 };
                    let name = if *name == "Γ" { "Gamma" } else { name };
                    rows.push(format!("{x:9.6} {y:9.6} {z:9.6} {steps:4}  ! {name}"));
                }
            }
            Some(("crystal_b", rows))
        }
        Points::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_and_lines_round_trip() {
        let crystal = Crystal::example();
        for points in [
            Points::Grid { has_gamma: true, counts: [4, 5, 6], shift: [0.; 3] },
            Points::Grid { has_gamma: true, counts: [2, 2, 1], shift: [0.5, 0.5, 0.] },
            Points::Grid { has_gamma: true, counts: [1; 3], shift: [0.; 3] },
            Points::Lines { count: 30 },
        ] {
            let mut input = Input::default();
            let (option, rows) = write(&points, &crystal).unwrap();
            input.set_card("K_POINTS", option, &rows);
            assert_eq!(read(&input, &crystal), points, "{}", input.text());
        }
        for text in
            ["K_POINTS crystal_b\n2\n0 0 0 10\n.5 0 0 1\n", "K_POINTS\n1\n0 0 0 1\n", "K_POINTS automatic\n"]
        {
            assert_eq!(read(&Input::new(text), &crystal), Points::Other);
        }
    }
}
