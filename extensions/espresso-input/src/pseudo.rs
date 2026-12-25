//! Pseudopotentials: which files there are for an element, and what they say about themselves.

use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    NormConserving,
    Ultrasoft,
    Paw,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pseudo {
    pub file: String,
    pub element: String,
    pub kind: Kind,
    /// Such as `PBE`, or as it is in the file if it is none of the usual ones.
    pub functional: String,
    pub electrons: f64,
    /// The cutoffs that it asks for, in Ry. Zero if it does not say.
    pub waves: f64,
    pub density: f64,
    /// Whether it is for calculations with spin-orbit coupling.
    pub has_orbit: bool,
}

fn functional(text: &str) -> String {
    let words = text.to_ascii_uppercase().replace(['-', '+'], " ");
    let words: Vec<_> = words.split_whitespace().collect();
    let name = match words[..] {
        ["SLA", "PW", "PBX" | "PBE", "PBC" | "PBE", ..] | ["PBE", ..] => "PBE",
        ["SLA", "PW", "PSX", "PSC", ..] | ["PBESOL", ..] => "PBEsol",
        ["SLA", "PZ" | "PW", "NOGX", "NOGC", ..] | ["PZ" | "LDA", ..] => "LDA",
        ["B88" | "SLA", "LYP", ..] | ["BLYP", ..] => "BLYP",
        _ => return words.join(" "),
    };
    name.into()
}

fn number(text: &str) -> f64 {
    text.trim().replace(['d', 'D'], "e").parse().ok().filter(|v: &f64| v.is_finite()).unwrap_or(0.)
}

/// Reads the start of a file.
pub fn read(file: &str, text: &str) -> Option<Pseudo> {
    let header = &text[text.find("<PP_HEADER")? + "<PP_HEADER".len()..];
    let mut pseudo = Pseudo { file: file.into(), ..Default::default() };
    let kind = |word: &str| match word.trim() {
        "PAW" => Kind::Paw,
        "US" | "USPP" => Kind::Ultrasoft,
        _ => Kind::NormConserving,
    };
    if let Some(lines) = header.trim_start().strip_prefix('>') {
        // The first version, with a value and then its name in each line.
        for line in lines.lines().take_while(|line| !line.contains("</PP_HEADER")) {
            let words: Vec<_> = line.split_whitespace().collect();
            let first = words.first().copied().unwrap_or_default();
            if line.contains("Element") {
                pseudo.element = first.into();
            } else if line.contains("Exchange-Correlation") {
                pseudo.functional = functional(line.split("Exchange").next().unwrap_or_default());
            } else if line.contains("Z valence") {
                pseudo.electrons = number(first);
            } else if line.contains("Suggested cutoff") {
                pseudo.waves = number(first);
                pseudo.density = words.get(1).map_or(0., |word| number(word));
            } else if line.contains("pseudopotential") || matches!(first, "NC" | "US" | "PAW") {
                pseudo.kind = kind(first);
            }
        }
    } else {
        let mut rest = header;
        while let Some(equal) = rest.find("=\"") {
            let (name, after) = (rest[..equal].trim(), &rest[equal + 2..]);
            if name.contains('>') {
                break;
            }
            let end = after.find('"')?;
            let value = &after[..end];
            match name {
                "element" => pseudo.element = value.trim().into(),
                "pseudo_type" => pseudo.kind = kind(value),
                "functional" => pseudo.functional = functional(value),
                "z_valence" => pseudo.electrons = number(value),
                "wfc_cutoff" => pseudo.waves = number(value),
                "rho_cutoff" => pseudo.density = number(value),
                "has_so" => pseudo.has_orbit = value.trim().to_ascii_lowercase().contains('t'),
                _ => {}
            }
            rest = &after[end + 1..];
        }
    }
    // The first version only says it in words.
    pseudo.has_orbit |= header.trim_start().starts_with('>') && text.contains("Fully-Relativistic");
    // Some only say it in words.
    let said = |what: &str| -> Option<f64> {
        let at = text.find(what)? + what.len();
        Some(number(text[at..].split_whitespace().next()?.trim_end_matches('.')))
    };
    if pseudo.waves <= 0. {
        pseudo.waves = said("Suggested minimum cutoff for wavefunctions:").unwrap_or(0.);
        pseudo.density =
            pseudo.density.max(said("Suggested minimum cutoff for charge density:").unwrap_or(0.));
    }
    (!pseudo.element.is_empty() && pseudo.electrons > 0.).then_some(pseudo)
}

/// Whether the name is that of a pseudopotential for an element, such as `Si.pbe-n-rrkjus.UPF`.
pub fn is_for(file: &str, element: &str) -> bool {
    let is_upf = Path::new(file).extension().is_some_and(|ending| ending.eq_ignore_ascii_case("upf"));
    let name: String = file.chars().take_while(char::is_ascii_alphabetic).collect();
    is_upf && !element.is_empty() && name.eq_ignore_ascii_case(element)
}

/// The best one first: PBE, without spin-orbit coupling, and one that says which cutoff it needs.
pub fn sort(all: &mut [Pseudo]) {
    let points = |pseudo: &Pseudo| {
        (pseudo.functional == "PBE") as u8 * 8
            + !pseudo.has_orbit as u8 * 4
            + (pseudo.waves > 0.) as u8 * 2
            + (pseudo.kind != Kind::NormConserving) as u8
    };
    all.sort_by(|a, b| points(b).cmp(&points(a)).then_with(|| b.file.cmp(&a.file)));
}

/// Remembers what was read, as these files are large and there may be many.
#[derive(Default)]
pub struct Library(HashMap<PathBuf, (Option<SystemTime>, Option<Pseudo>)>);

impl Library {
    pub fn get(&mut self, path: &Path) -> Option<Pseudo> {
        // The header is near the start, after some words about how it was made.
        const START: u64 = 1 << 18;
        let time = std::fs::metadata(path).ok().filter(|m| m.is_file())?.modified().ok();
        if let Some((_, known)) = self.0.get(path).filter(|(old, _)| *old == time && time.is_some()) {
            return known.clone();
        }
        let mut bytes = vec![];
        File::open(path).ok()?.take(START).read_to_end(&mut bytes).ok()?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let pseudo = read(&name, &String::from_utf8_lossy(&bytes));
        self.0.insert(path.to_owned(), (time, pseudo.clone()));
        pseudo
    }

    /// All for an element in a folder, the best one first.
    pub fn all(&mut self, folder: &Path, element: &str) -> Vec<Pseudo> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
        let names: Vec<_> = names.filter(|name| is_for(name, element)).collect();
        let found = names.iter().filter_map(|name| self.get(&folder.join(name)));
        let mut all: Vec<_> = found.filter(|pseudo| pseudo.element == element).collect();
        sort(&mut all);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: &str = "<UPF version=\"2.0.1\">\n<PP_INFO>\n Suggested minimum cutoff for wavefunctions:  75. Ry\n</PP_INFO>\n<PP_HEADER generated=\"with &quot;atomic&quot; > 6.3\" author=\"ADC\" element=\"Ni\" pseudo_type=\"PAW\" has_so=\"false\" functional=\" SLA  PW   PBX  PBC\" z_valence=\"1.800000000000e1\" wfc_cutoff=\"7.464262742512e1\" rho_cutoff=\"4.758139515866e2\"/>\n<PP_MESH dx=\"1\" element=\"no\">";
    const OLD: &str = "<PP_HEADER>\n   0                   Version Number\n   O                    Element\n   US                  Ultrasoft pseudopotential\n    F                  Nonlinear Core Correction\n SLA  PW   PBE  PBE     PBE  Exchange-Correlation functional\n    6.00000000000      Z valence\n  -31.40000000000      Total energy\n   25.0  200.0         Suggested cutoff for wfc and rho\n</PP_HEADER>\n";

    #[test]
    fn both_versions_say_what_they_are() {
        let nickel = read("Ni.UPF", NEW).unwrap();
        assert_eq!(
            (nickel.element.as_str(), nickel.kind, nickel.functional.as_str()),
            ("Ni", Kind::Paw, "PBE")
        );
        assert_eq!((nickel.electrons, nickel.waves.round(), nickel.density.round()), (18., 75., 476.));
        let oxygen = read("O.UPF", OLD).unwrap();
        assert_eq!((oxygen.element.as_str(), oxygen.kind), ("O", Kind::Ultrasoft));
        assert_eq!((oxygen.functional.as_str(), oxygen.electrons), ("PBE", 6.));
        assert_eq!((oxygen.waves, oxygen.density), (25., 200.));
        assert!(!oxygen.has_orbit);
        let said = "<PP_INFO>\nThe Pseudo was generated with a Fully-Relativistic Calculation\n</PP_INFO>\n";
        assert!(read("O.UPF", &format!("{said}{OLD}")).unwrap().has_orbit);
        let silent = read("Ni.UPF", &NEW.replace("7.464262742512e1", "0.0")).unwrap();
        assert_eq!(silent.waves, 75.);
        for end in 0..NEW.len() {
            read("x", &NEW[..end]);
        }
        let names = [" SLA  PZ   NOGX NOGC", "SLA PW PSX PSC", "PBESOL", "PBE", "SLA-PW-PBX-PBC", "TPSS"];
        assert_eq!(names.map(functional), ["LDA", "PBEsol", "PBEsol", "PBE", "PBE", "TPSS"]);
    }

    #[test]
    fn names_belong_to_elements() {
        assert!(
            is_for("Si.pbe-n.UPF", "Si") && is_for("si_pbe_v1.upf", "Si") && is_for("C_3.98148.UPF", "C")
        );
        assert!(
            !is_for("Si.pbe-n.UPF", "S") && !is_for("CorelUSPBE.RRKJ3.UPF", "C") && !is_for("Si.txt", "Si")
        );
    }
}
