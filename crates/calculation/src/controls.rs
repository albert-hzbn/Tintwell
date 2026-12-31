//! Building the controls of a form, and writing their numbers.

use extension::form::{Control, Field, Group, Range};

pub fn options(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter().map(|(value, name)| (value.to_string(), name.to_string())).collect()
}

pub fn range(from: f64, to: f64, step: f64, unit: &str, good: (f64, f64)) -> Control {
    Control::Number(Range { from, to, step, unit: unit.into(), good: Some(good), ..Default::default() })
}

pub fn powers(from: f64, to: f64, step: f64, unit: &str, good: (f64, f64)) -> Control {
    let unit = unit.into();
    Control::Number(Range { from, to, step, is_power: true, unit, good: Some(good), ..Default::default() })
}

/// Says what the ends of a slider mean.
pub fn between(left: &str, control: Control, right: &str) -> Control {
    match control {
        Control::Number(range) => Control::Number(Range { ends: Some((left.into(), right.into())), ..range }),
        other => other,
    }
}

/// How dense the k-points are, as their distance in 1/Å. `usual` is the suggested one.
pub fn spacing(usual: f64) -> Control {
    let control = range(0.8, 0.08, 0.02, "1/Å", (usual * 0.7, usual * 1.1));
    between("faster", control, "more exact")
}

/// Adds the value that is set if it is none of the usual ones, so that the form does not hide it.
pub fn with_own(mut all: Vec<(String, String)>, value: &str) -> Control {
    if !all.iter().any(|(option, _)| option == value) {
        all.push((value.to_owned(), if value == "own" { "Your own".into() } else { value.to_owned() }));
    }
    Control::Choice(all)
}

/// A number as in an input file.
pub fn written(value: f64) -> String {
    let size = value.abs();
    if size > 0. && size < 0.001 {
        let power = (size.log10() + 1e-9).floor() as i32;
        format!("{}E-{:02}", (value / 10f64.powi(power) * 100.).round() / 100., -power)
    } else {
        format!("{}", (value * 1e6).round() / 1e6)
    }
}

/// How many atoms there are, in words.
pub fn counted(atoms: usize) -> String {
    format!("{atoms} {}", if atoms == 1 { "atom" } else { "atoms" })
}

/// The value of a field as people read it.
pub fn shown(field: &Field) -> String {
    match &field.control {
        Control::Switch => if field.value == "on" { "on" } else { "off" }.into(),
        Control::Choice(all) => {
            all.iter().find(|(value, _)| *value == field.value).map_or(field.value.clone(), |(_, name)| {
                // What is in brackets explains the name, and would be too long here.
                name.split(" (").next().unwrap_or(name).to_owned()
            })
        }
        Control::Cards(cards) => {
            let card = cards.iter().find(|card| card.value == field.value);
            card.map_or(&field.value, |card| &card.name).clone()
        }
        Control::Number(range) if !range.unit.is_empty() => format!("{} {}", field.value, range.unit),
        Control::Number(_) | Control::Words => field.value.clone(),
    }
}

/// Folds a group, with these of its values beside its name.
pub fn folded(name: &str, fields: Vec<Field>, shows: &[&str]) -> Group {
    let shows = shows.iter().filter_map(|id| fields.iter().find(|field| field.id == *id));
    let values: Vec<_> = shows
        .map(|field| match field.control {
            Control::Switch => format!("{} {}", field.name, shown(field)),
            // A bare number says nothing.
            Control::Number(ref range) if range.unit.is_empty() => {
                format!("{} {}", if field.tag.is_empty() { &field.name } else { &field.tag }, field.value)
            }
            _ => shown(field),
        })
        .filter(|value| !value.is_empty())
        .collect();
    Group { name: name.into(), summary: values.join(" · "), is_folded: true, fields }
}

/// Adds what would be better to each field: what solves its problem, or the usual value if it has another one.
/// `free` are fields that are a choice of the user, and never have a usual value.
pub fn suggest(groups: &mut [Group], usual: &[Group], free: &[&str], fix: impl Fn(&str) -> Option<String>) {
    let usual: Vec<_> = usual.iter().flat_map(|group| &group.fields).collect();
    for field in groups.iter_mut().flat_map(|group| &mut group.fields) {
        let fixed = (!field.problem.is_empty()).then(|| fix(&field.id)).flatten();
        let usual = || {
            // Another kind of value is not comparable.
            let is_it = |other: &&&Field| {
                let kind = std::mem::discriminant(&other.control);
                other.id == field.id && kind == std::mem::discriminant(&field.control)
            };
            let known = usual.iter().find(is_it).filter(|_| !free.contains(&field.id.as_str()));
            known.map(|other| other.value.clone())
        };
        field.suggested = fixed.or_else(usual).filter(|value| *value != field.value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_people_do() {
        assert_eq!([1e-5, 0.02, 520., -0.05].map(written), ["1E-05", "0.02", "520", "-0.05"]);
    }

    #[test]
    fn a_folded_group_says_what_is_in_it() {
        let field = |id: &str, control, value: &str| Field {
            id: id.into(),
            name: "Name".into(),
            tag: String::new(),
            hint: String::new(),
            control,
            value: value.into(),
            is_set: true,
            problem: String::new(),
            suggested: None,
        };
        let fields = vec![
            field("a", range(1., 9., 1., "eV", (2., 3.)), "5"),
            field("b", Control::Switch, "on"),
            field("c", Control::Choice(options(&[("0", "Gaussian (always safe)")])), "0"),
        ];
        assert_eq!(folded("All", fields, &["c", "a", "b"]).summary, "Gaussian · 5 eV · Name on");
    }
}
