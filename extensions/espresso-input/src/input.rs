//! The text of an input for pw.x. Changes leave everything else in it as it is, also comments.

use std::ops::Range;

/// The lists in the order in which pw.x reads them.
const LISTS: [&str; 5] = ["CONTROL", "SYSTEM", "ELECTRONS", "IONS", "CELL"];

const CARDS: [&str; 11] = [
    "ATOMIC_SPECIES",
    "ATOMIC_POSITIONS",
    "K_POINTS",
    "ADDITIONAL_K_POINTS",
    "CELL_PARAMETERS",
    "OCCUPATIONS",
    "CONSTRAINTS",
    "ATOMIC_VELOCITIES",
    "ATOMIC_FORCES",
    "SOLVENTS",
    "HUBBARD",
];

/// A setting such as `ecutwfc = 50`, as places in the text.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    /// In lowercase letters and without spaces, such as `celldm(1)`.
    key: String,
    start: usize,
    value: Range<usize>,
}

/// A part such as `&SYSTEM … /`.
#[derive(Clone, Debug, PartialEq)]
struct List {
    /// In capital letters.
    name: String,
    /// Where the `/` is that ends it, or the end of the text.
    end: usize,
    /// After that.
    after: usize,
}

/// A part such as `K_POINTS automatic` with its rows.
#[derive(Clone, Debug, PartialEq)]
struct Card {
    name: String,
    /// The word after the name, in lowercase letters and without brackets.
    option: String,
    /// From its name to the end of its last row.
    range: Range<usize>,
    /// The rows without comments.
    rows: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Input {
    text: String,
    items: Vec<Item>,
    lists: Vec<List>,
    cards: Vec<Card>,
}

fn without_comment(line: &str) -> &str {
    line[..line.find(['!', '#']).unwrap_or(line.len())].trim()
}

/// Reads one list from the place after its name.
fn read_list(text: &str, mut at: usize, items: &mut Vec<Item>) -> (usize, usize) {
    let bytes = text.as_bytes();
    let blank = |mut at: usize| {
        while bytes.get(at).is_some_and(|b| *b == b' ' || *b == b'\t') {
            at += 1;
        }
        at
    };
    let line_end = |at: usize| text[at..].find('\n').map_or(text.len(), |end| at + end);
    while at < bytes.len() {
        match bytes[at] {
            b'/' => return (at, at + 1),
            b'&' => {
                // Old inputs end with `&end`. Anything else is the next list, and the end is missing.
                let is_end = text[at..].get(..4).is_some_and(|word| word.eq_ignore_ascii_case("&end"));
                return (at, if is_end { at + 4 } else { at });
            }
            b'!' => at = line_end(at),
            quote @ (b'\'' | b'"') => {
                let rest = &bytes[at + 1..];
                at = rest.iter().position(|b| *b == quote).map_or(text.len(), |end| at + end + 2);
            }
            letter if letter.is_ascii_alphabetic() => {
                let start = at;
                while bytes.get(at).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
                    at += 1;
                }
                let mut end = at;
                if bytes.get(blank(at)) == Some(&b'(')
                    && let Some(close) = text[at..line_end(at)].find(')')
                {
                    end = at + close + 1;
                }
                let equal = blank(end);
                if bytes.get(equal) != Some(&b'=') {
                    continue;
                }
                let key: String = text[start..end].chars().filter(|c| !c.is_whitespace()).collect();
                let from = blank(equal + 1);
                let to = match bytes.get(from) {
                    Some(quote @ (b'\'' | b'"')) => {
                        let rest = &text[from + 1..line_end(from)];
                        rest.find(*quote as char).map_or(line_end(from), |end| from + end + 2)
                    }
                    _ => {
                        let is_end = |c: char| c.is_whitespace() || matches!(c, ',' | '/' | '!');
                        text[from..].find(is_end).map_or(text.len(), |end| from + end)
                    }
                };
                items.push(Item { key: key.to_ascii_lowercase(), start, value: from..to });
                at = to;
            }
            _ => at += 1,
        }
    }
    (text.len(), text.len())
}

impl Input {
    pub fn new(text: &str) -> Input {
        let mut input = Input { text: text.to_owned(), ..Default::default() };
        input.scan();
        input
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn scan(&mut self) {
        let text = std::mem::take(&mut self.text);
        (self.items, self.lists, self.cards) = (vec![], vec![], vec![]);
        let mut at = 0;
        while at < text.len() {
            let end = text[at..].find('\n').map_or(text.len(), |end| at + end + 1);
            let line = &text[at..end];
            let start = at + line.len() - line.trim_start().len();
            if let Some(rest) = line.trim_start().strip_prefix('&') {
                let name: String =
                    rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let (list_end, after) = read_list(&text, start + 1 + name.len(), &mut self.items);
                self.lists.push(List { name: name.to_ascii_uppercase(), end: list_end, after });
                at = after.max(start + 1);
                continue;
            }
            let code = without_comment(line);
            let is_break = |c: char| c.is_whitespace() || matches!(c, '{' | '(');
            let name = code.split(is_break).next().unwrap_or_default().to_ascii_uppercase();
            if CARDS.contains(&name.as_str()) {
                let option =
                    code[name.len()..].trim_matches(|c: char| c.is_whitespace() || "{}()".contains(c));
                let option = option.to_ascii_lowercase();
                let range = start..start + line.trim().len();
                self.cards.push(Card { name, option, range, rows: vec![] });
            } else if !code.is_empty()
                && let Some(card) = self.cards.last_mut()
            {
                card.rows.push(code.to_owned());
                card.range.end = start + line.trim().len();
            }
            at = end;
        }
        self.text = text;
    }

    fn replace(&mut self, range: Range<usize>, with: &str) {
        self.text.replace_range(range, with);
        self.scan();
    }

    /// The last one counts if a setting is there twice.
    fn find(&self, key: &str) -> Option<&Item> {
        self.items.iter().rev().find(|item| item.key.eq_ignore_ascii_case(key))
    }

    /// The value of a setting, without quotes.
    pub fn get(&self, key: &str) -> Option<&str> {
        let value = &self.text[self.find(key)?.value.clone()];
        Some(value.trim_matches(['\'', '"']).trim())
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key)?.replace(['d', 'D'], "e").parse().ok().filter(|value: &f64| value.is_finite())
    }

    pub fn is_on(&self, key: &str) -> Option<bool> {
        let letter = self.get(key)?.trim_start_matches('.').chars().next()?;
        Some(letter.eq_ignore_ascii_case(&'t'))
    }

    /// The keys that start like this.
    pub fn keys(&self, start: &str) -> Vec<String> {
        let keys = self.items.iter().map(|item| item.key.clone());
        keys.filter(|key| key.starts_with(start)).collect()
    }

    /// Adds a list if it is missing, which pw.x needs for some tasks even if nothing is in it.
    pub fn add_list(&mut self, name: &str) {
        if self.lists.iter().any(|list| list.name == name) {
            return;
        }
        let place = |name: &str| LISTS.iter().position(|list| *list == name).unwrap_or(LISTS.len());
        let before = self.lists.iter().rev().find(|list| place(&list.name) < place(name));
        let (at, text) = match before {
            Some(list) => {
                // After the rest of the line, which may be a comment.
                let end = self.text[list.after..].find('\n').map(|end| list.after + end + 1);
                match end {
                    Some(end) => (end, format!("&{name}\n/\n")),
                    None => (self.text.len(), format!("\n&{name}\n/\n")),
                }
            }
            None => (0, format!("&{name}\n/\n")),
        };
        self.replace(at..at, &text);
    }

    /// Takes a list out if nothing is in it.
    pub fn remove_empty_list(&mut self, name: &str) {
        let Some(list) = self.lists.iter().find(|list| list.name == name) else { return };
        let Some(start) = self.text[..list.end].rfind('&') else { return };
        if self.text[start + 1 + name.len()..list.end].trim().is_empty() {
            let next = self.text[list.after..].starts_with('\n') as usize;
            self.replace(start..list.after + next, "");
        }
    }

    /// Changes a setting where it is, or adds it to the end of its list. The value has its quotes already.
    pub fn set(&mut self, list: &str, key: &str, value: &str, comment: &str) {
        if let Some(item) = self.find(key) {
            let range = item.value.clone();
            let after = &self.text[range.end..];
            let spaces = after.len() - after.trim_start_matches(' ').len();
            // The comment stays in its column if there is room.
            if after[spaces..].starts_with('!') && spaces > 0 {
                let longer = value.len() as isize - range.len() as isize;
                let spaces_then = (spaces as isize - longer).max(1) as usize;
                return self.replace(
                    range.start..range.end + spaces,
                    &format!("{value}{}", " ".repeat(spaces_then)),
                );
            }
            return self.replace(range, value);
        }
        self.add_list(list);
        let Some(found) = self.lists.iter().find(|other| other.name == list) else { return };
        let setting = format!("  {key:<16} = {value}");
        let line =
            if comment.is_empty() { format!("{setting}\n") } else { format!("{setting:<38} ! {comment}\n") };
        let line_start = self.text[..found.end].rfind('\n').map_or(0, |at| at + 1);
        let (end, is_alone) = (found.end, self.text[line_start..found.end].trim().is_empty());
        match is_alone {
            true => self.replace(line_start..line_start, &line),
            false => self.replace(end..end, &format!("\n{line}")),
        }
    }

    pub fn remove(&mut self, key: &str) {
        while let Some(item) = self.find(key) {
            let (mut start, mut end) = (item.start, item.value.end);
            let line_start = self.text[..start].rfind('\n').map_or(0, |at| at + 1);
            let line_end = self.text[end..].find('\n').map_or(self.text.len(), |at| end + at + 1);
            let after = self.text[end..line_end].trim_start_matches([' ', '\t', ',']).trim_end();
            let is_alone = self.text[line_start..start].trim().is_empty()
                && (after.is_empty() || after.starts_with('!'));
            if is_alone {
                (start, end) = (line_start, line_end);
            } else {
                // With the comma after it and the spaces up to the next one.
                let rest = &self.text[end..line_end];
                let gap = rest.len() - rest.trim_start_matches([' ', '\t', ',']).len();
                end += gap;
            }
            self.replace(start..end, "");
        }
    }

    /// The same with one setting on each line and without comments, which every reader understands.
    pub fn plain(&self) -> String {
        let mut text = "&system\n".to_owned();
        for item in &self.items {
            text += &format!("{} = {}\n", item.key, &self.text[item.value.clone()]);
        }
        text += "/\n";
        for card in &self.cards {
            text += &format!("{} {}\n", card.name, card.option);
            card.rows.iter().for_each(|row| text += &format!("{row}\n"));
        }
        text
    }

    fn card(&self, name: &str) -> Option<&Card> {
        self.cards.iter().find(|card| card.name == name)
    }

    /// The option and the rows of a card.
    pub fn rows(&self, name: &str) -> Option<(&str, &[String])> {
        self.card(name).map(|card| (card.option.as_str(), &card.rows[..]))
    }

    /// Changes a card where it is, or adds it to the end.
    pub fn set_card(&mut self, name: &str, option: &str, rows: &[String]) {
        let head = if option.is_empty() { name.to_owned() } else { format!("{name} {option}") };
        let text = std::iter::once(head).chain(rows.iter().cloned()).collect::<Vec<_>>().join("\n");
        match self.card(name).map(|card| card.range.clone()) {
            Some(range) => self.replace(range, &text),
            None => {
                let gap = match self.text.as_str() {
                    text if text.is_empty() || text.ends_with("\n\n") => "",
                    text if text.ends_with('\n') => "\n",
                    _ => "\n\n",
                };
                let end = self.text.len();
                self.replace(end..end, &format!("{gap}{text}\n"));
            }
        }
    }

    pub fn remove_card(&mut self, name: &str) {
        let Some(range) = self.card(name).map(|card| card.range.clone()) else { return };
        // With the empty line before it.
        let start = self.text[..range.start].trim_end().len();
        let start = if start == 0 { 0 } else { start + 1 };
        let end = (range.end + self.text[range.end..].starts_with('\n') as usize).min(self.text.len());
        self.replace(start.min(range.start)..end, "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "! mine\n&control\n  calculation='scf', prefix = \"a=1/2!\" ! ecutwfc = 1\n/\n&SYSTEM ibrav=2 nat=2,\n  celldm (1) = 10.26\n  ecutwfc = 30.D0   ! low\n  ntyp=1 /\n&electrons\n&end\nATOMIC_SPECIES\n Si 28 Si.upf\n\n# here\nK_POINTS {automatic}\n 4 4 4 0 0 0 ! few\n";

    #[test]
    fn inputs_of_all_styles_are_read() {
        let input = Input::new(OWN);
        assert_eq!((input.get("calculation"), input.get("PREFIX")), (Some("scf"), Some("a=1/2!")));
        assert_eq!((input.number("nat"), input.number("celldm(1)")), (Some(2.), Some(10.26)));
        assert_eq!((input.number("ecutwfc"), input.number("ntyp")), (Some(30.), Some(1.)));
        assert_eq!(input.rows("K_POINTS").unwrap(), ("automatic", &["4 4 4 0 0 0".to_owned()][..]));
        assert_eq!(input.rows("ATOMIC_SPECIES").unwrap().1, ["Si 28 Si.upf"]);
        assert_eq!(input.lists.len(), 3);
        // Damaged ones do not hurt.
        for end in 0..OWN.len() {
            let mut input = Input::new(&OWN[..end]);
            input.set("SYSTEM", "ecutwfc", "50", "x");
            input.set_card("K_POINTS", "gamma", &[]);
            input.remove("nat");
            input.remove_card("ATOMIC_SPECIES");
        }
    }

    #[test]
    fn changes_leave_the_rest_alone() {
        let mut input = Input::new(OWN);
        input.set("SYSTEM", "ecutwfc", "50", "");
        input.set("CONTROL", "prefix", "'b'", "");
        input.set("SYSTEM", "nat", "3", "");
        let wanted = OWN.replace("30.D0   ! low", "50      ! low").replace("\"a=1/2!\" !", "'b'      !");
        assert_eq!(input.text(), wanted.replace("nat=2", "nat=3"));
        let before = input.text().to_owned();
        input.set("SYSTEM", "nspin", "2", "spins");
        input.set("IONS", "ion_dynamics", "'bfgs'", "");
        assert_eq!((input.number("nspin"), input.get("ion_dynamics")), (Some(2.), Some("bfgs")));
        assert!(
            input.text().contains("&end\n&IONS\n  ion_dynamics     = 'bfgs'\n/\nATOMIC"),
            "{}",
            input.text()
        );
        input.remove("nspin");
        input.remove("ion_dynamics");
        input.remove_empty_list("IONS");
        assert_eq!(input.text().replace("ntyp=1 \n/", "ntyp=1 /"), before);
        input.remove("calculation");
        assert!(input.text().contains("\n  prefix = 'b'"), "{}", input.text());
        input.set_card("K_POINTS", "gamma", &[]);
        assert!(
            input.text().contains("# here\nK_POINTS gamma ! few\n")
                || input.text().ends_with("K_POINTS gamma\n")
        );
        input.set_card("HUBBARD", "(ortho-atomic)", &["U Si-3p 1".into()]);
        assert_eq!(input.rows("HUBBARD").unwrap().0, "ortho-atomic");
        input.remove_card("HUBBARD");
        assert!(!input.text().contains("HUBBARD") && input.text().contains("K_POINTS"));
    }

    #[test]
    fn an_input_grows_from_nothing() {
        let mut input = Input::default();
        input.set("SYSTEM", "ecutwfc", "50", "in Ry");
        input.set("CONTROL", "calculation", "'scf'", "");
        input.add_list("ELECTRONS");
        input.set_card("K_POINTS", "automatic", &["2 2 2 0 0 0".into()]);
        let wanted = "&CONTROL\n  calculation      = 'scf'\n/\n&SYSTEM\n  ecutwfc          = 50                ! in Ry\n/\n&ELECTRONS\n/\n\nK_POINTS automatic\n2 2 2 0 0 0\n";
        assert_eq!(input.text(), wanted);
    }
}
