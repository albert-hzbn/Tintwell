//! The text of an INCAR. Changes leave everything else in it as it is, also comments.

/// A place of a setting: the line, and the part of it that is the value.
struct Found {
    line: usize,
    /// The part between two semicolons, with the name.
    part: std::ops::Range<usize>,
    value: std::ops::Range<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Incar {
    lines: Vec<String>,
}

/// Where the comment of a line starts.
fn code(line: &str) -> usize {
    line.find(['#', '!']).unwrap_or(line.len())
}

impl Incar {
    pub fn new(text: &str) -> Incar {
        Incar { lines: text.lines().map(str::to_owned).collect() }
    }

    pub fn text(&self) -> String {
        self.lines.iter().map(|line| format!("{line}\n")).collect()
    }

    fn find(&self, tag: &str) -> Option<Found> {
        for (index, line) in self.lines.iter().enumerate() {
            let mut start = 0;
            for part in line[..code(line)].split(';') {
                let range = start..start + part.len();
                start = range.end + 1;
                let Some((name, value)) = part.split_once('=') else { continue };
                if name.trim().eq_ignore_ascii_case(tag) {
                    let from = range.start + name.len() + 1 + (value.len() - value.trim_start().len());
                    let value = from..(from + value.trim().len()).max(from);
                    return Some(Found { line: index, part: range, value: value.start..value.end });
                }
            }
        }
        None
    }

    /// The value of a setting. VASP takes the first if it is there twice.
    pub fn get(&self, tag: &str) -> Option<&str> {
        let found = self.find(tag)?;
        self.lines[found.line].get(found.value)
    }

    pub fn number(&self, tag: &str) -> Option<f64> {
        let word = self.get(tag)?.split_whitespace().next()?;
        word.replace(['d', 'D'], "e").parse().ok().filter(|v: &f64| v.is_finite())
    }

    /// Whether it is on. VASP looks at the first letter, after a point.
    pub fn is_on(&self, tag: &str) -> Option<bool> {
        let word = self.get(tag)?.trim_start_matches('.').chars().next()?;
        Some(word.eq_ignore_ascii_case(&'t'))
    }

    /// Changes a setting where it is, or adds it to the end of its group.
    pub fn set(&mut self, tag: &str, value: &str, group: &str, comment: &str) {
        if let Some(found) = self.find(tag) {
            let line = &mut self.lines[found.line];
            // The comment stays in its column if there is room.
            let longer = value.len() as isize - found.value.len() as isize;
            let after = &line[found.value.end..];
            let spaces = after.len() - after.trim_start_matches(' ').len();
            if after.trim_start().starts_with(['#', '!']) {
                let spaces = " ".repeat((spaces as isize - longer).max(1) as usize);
                *line = format!("{}{value}{spaces}{}", &line[..found.value.start], after.trim_start());
            } else {
                line.replace_range(found.value, value);
            }
            return;
        }
        let setting = format!("{tag:<8} = {value}");
        let line = if comment.is_empty() { setting } else { format!("{setting:<28} # {comment}") };
        let heading = format!("# {group}");
        match self.lines.iter().position(|line| is_heading(line, group)) {
            Some(at) => {
                let rest = &self.lines[at + 1..];
                let end = rest.iter().position(|line| line.trim().is_empty()).unwrap_or(rest.len());
                self.lines.insert(at + 1 + end, line);
            }
            None => {
                if self.lines.last().is_some_and(|line| !line.trim().is_empty()) {
                    self.lines.push(String::new());
                }
                self.lines.extend([heading, line]);
            }
        }
    }

    pub fn remove(&mut self, tag: &str) {
        while let Some(found) = self.find(tag) {
            let line = &mut self.lines[found.line];
            let is_alone = line[..code(line)].split(';').filter(|part| !part.trim().is_empty()).count() < 2;
            if !is_alone {
                // With the semicolon after it, or before it if it is the last.
                let has_next = line[found.part.end..].starts_with(';');
                let start = if has_next { found.part.start } else { found.part.start.saturating_sub(1) };
                line.replace_range(start..found.part.end + has_next as usize, "");
                continue;
            }
            self.lines.remove(found.line);
            // A heading without settings goes too.
            let is_blank =
                |lines: &[String], at: usize| lines.get(at).is_none_or(|line| line.trim().is_empty());
            if let Some(above) = found.line.checked_sub(1)
                && GROUPS.iter().any(|group| is_heading(&self.lines[above], group))
                && is_blank(&self.lines, found.line)
            {
                self.lines.remove(above);
                if above > 0 && is_blank(&self.lines, above - 1) && is_blank(&self.lines, above) {
                    self.lines.remove(above - 1);
                }
            }
        }
    }
}

pub const ACCURACY: &str = "Accuracy";
pub const FILLING: &str = "Smearing";
pub const MAGNETISM: &str = "Magnetism";
pub const PHYSICS: &str = "Functional and corrections";
pub const MOTION: &str = "Atom movement";
pub const OUTPUT: &str = "Output files";
pub const SPEED: &str = "Parallel run";
const GROUPS: [&str; 7] = [ACCURACY, FILLING, MAGNETISM, PHYSICS, MOTION, OUTPUT, SPEED];
/// What they were called before, in files that are still around.
const OLD_GROUPS: [(&str, &str); 5] = [
    (FILLING, "Filling of the levels"),
    (PHYSICS, "Physics"),
    (MOTION, "Motion of the atoms"),
    (OUTPUT, "Output"),
    (SPEED, "Speed"),
];

/// Whether a line is the heading of a group.
fn is_heading(line: &str, group: &str) -> bool {
    let Some(name) = line.trim().strip_prefix("# ") else { return false };
    name == group || OLD_GROUPS.contains(&(group, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_leave_the_rest_alone() {
        let text = "System = my run ! ENCUT = 1\n encut=400 ; PREC = Normal; # both\nMAGMOM = 2*5.0 \\\n\n  # by hand\nISIF = 2      # keep\n";
        let mut incar = Incar::new(text);
        assert_eq!((incar.get("ENCUT"), incar.get("prec")), (Some("400"), Some("Normal")));
        assert_eq!(incar.text(), text);
        incar.set("ENCUT", "520", ACCURACY, "");
        incar.set("ISIF", "3000000000", MOTION, "not used");
        let changed = text.replace("encut=400", "encut=520").replace("2      # keep", "3000000000 # keep");
        assert_eq!(incar.text(), changed);
        incar.remove("ENCUT");
        incar.remove("PREC");
        assert!(incar.get("PREC").is_none() && !incar.text().contains("Normal"), "{}", incar.text());
        assert!(incar.text().contains("ENCUT = 1") && incar.text().contains("# by hand"));
    }

    #[test]
    fn groups_come_and_go() {
        let mut incar = Incar::default();
        incar.set("ENCUT", "520", ACCURACY, "in eV");
        incar.set("NSW", "10", MOTION, "");
        incar.set("PREC", "Accurate", ACCURACY, "");
        let text = "# Accuracy\nENCUT    = 520               # in eV\nPREC     = Accurate\n\n# Atom movement\nNSW      = 10\n";
        assert_eq!(incar.text(), text);
        incar.remove("NSW");
        assert!(!incar.text().contains("movement"));
        // The headings of older files are known too.
        let mut old = Incar::new("# Speed\nKPAR = 2\n");
        old.set("NCORE", "4", SPEED, "");
        assert_eq!(old.text().matches('#').count(), 1);
        old.remove("KPAR");
        old.remove("NCORE");
        assert_eq!(old.text(), "");
        assert_eq!(Incar::new("LWAVE = .FALSE.").is_on("LWAVE"), Some(false));
        assert_eq!(Incar::new("LWAVE = T").is_on("LWAVE"), Some(true));
        assert_eq!(Incar::new("EDIFF = 1d-6").number("EDIFF"), Some(1e-6));
        assert_eq!(Incar::new("NSW =").get("NSW"), Some(""));
    }
}
