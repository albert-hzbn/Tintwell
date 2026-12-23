//! The words, items and loops of a CIF file.

use std::collections::BTreeMap;

use crate::text::lines;

#[derive(Default)]
pub(super) struct Loop {
    pub(super) tags: Vec<String>,
    pub(super) values: Vec<String>,
}

#[derive(Default)]
pub(super) struct Block {
    pub(super) name: String,
    pub(super) items: BTreeMap<String, String>,
    loops: Vec<Loop>,
}

struct Token {
    text: String,
    quoted: bool,
}

pub(super) fn is_space(c: u8) -> bool {
    crate::text::is_space(c as char)
}

pub(super) fn parse(text: &str) -> Vec<Block> {
    let all = lines(text, true);
    let mut tokens: Vec<Token> = Vec::new();
    let mut n = 0;
    while n < all.len() {
        let line = all[n];
        n += 1;
        if line.starts_with(';') {
            // A text field, up to the next line starting with ';'.
            let mut field = line[1..].to_string();
            while n < all.len() {
                let l = all[n];
                n += 1;
                if l.starts_with(';') {
                    break;
                }
                field.push('\n');
                field.push_str(l);
            }
            tokens.push(Token { text: field, quoted: true });
            continue;
        }
        let mut line = line.to_string();
        let mut i = 0;
        loop {
            let b = line.as_bytes();
            while i < b.len() && is_space(b[i]) {
                i += 1;
            }
            if i >= b.len() || b[i] == b'#' {
                break;
            }
            if line[i..].starts_with("\"\"\"") || line[i..].starts_with("'''") {
                // CIF 2 triple-quoted string, across lines if needed.
                let delimiter = line[i..i + 3].to_string();
                let mut field = String::new();
                let mut from = i + 3;
                let mut close = line[from..].find(&delimiter).map(|c| from + c);
                let mut ended = false;
                while close.is_none() {
                    field.push_str(&line[from..]);
                    field.push('\n');
                    if n >= all.len() {
                        ended = true;
                        break;
                    }
                    line = all[n].to_string();
                    n += 1;
                    from = 0;
                    close = line.find(&delimiter);
                }
                if ended || close.is_none() {
                    tokens.push(Token { text: field, quoted: true });
                    break;
                }
                let c = close.unwrap();
                field.push_str(&line[from..c]);
                tokens.push(Token { text: field, quoted: true });
                i = c + 3;
                continue;
            }
            if b[i] == b'\'' || b[i] == b'"' {
                let quote = b[i];
                let mut close = i + 1;
                while close < b.len()
                    && !(b[close] == quote && (close + 1 == b.len() || is_space(b[close + 1])))
                {
                    close += 1;
                }
                let end = close.min(b.len());
                tokens.push(Token { text: line[i + 1..end].to_string(), quoted: true });
                i = close + 1;
                continue;
            }
            let start = i;
            while i < b.len() && !is_space(b[i]) {
                i += 1;
            }
            tokens.push(Token { text: line[start..i].to_string(), quoted: false });
        }
    }
    let tag_of = |v: &str| v.to_ascii_lowercase().replace('.', "_");
    let keyword = |t: &Token| {
        if t.quoted {
            return false;
        }
        let w = t.text.to_ascii_lowercase();
        w.starts_with("data_") || w == "loop_" || w.starts_with("save_") || w == "global_" || w == "stop_"
    };
    let is_tag = |t: &Token| !t.quoted && t.text.starts_with('_');
    let mut blocks: Vec<Block> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        let word = if token.quoted { String::new() } else { token.text.to_ascii_lowercase() };
        if word.starts_with("data_") {
            blocks.push(Block { name: token.text[5..].to_string(), ..Default::default() });
            i += 1;
        } else if word == "loop_" {
            let mut l = Loop::default();
            i += 1;
            while i < tokens.len() && is_tag(&tokens[i]) {
                l.tags.push(tag_of(&tokens[i].text));
                i += 1;
            }
            while i < tokens.len() && !is_tag(&tokens[i]) && !keyword(&tokens[i]) {
                l.values.push(tokens[i].text.clone());
                i += 1;
            }
            if !l.tags.is_empty() {
                if blocks.is_empty() {
                    blocks.push(Block::default());
                }
                blocks.last_mut().unwrap().loops.push(l);
            }
        } else if is_tag(token) {
            let tag = tag_of(&token.text);
            i += 1;
            if i < tokens.len() && !is_tag(&tokens[i]) && !keyword(&tokens[i]) {
                if blocks.is_empty() {
                    blocks.push(Block::default());
                }
                blocks.last_mut().unwrap().items.insert(tag, tokens[i].text.clone());
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    blocks
}

/// A CIF number without its uncertainty; None for '?' and '.'.
pub(super) fn cif_number(value: &str) -> Option<f64> {
    let text = &value[..value.find('(').unwrap_or(value.len())];
    if text.is_empty() || text == "?" || text == "." {
        return None;
    }
    crate::text::number_full(text)
}

impl Loop {
    pub(super) fn column(&self, tag: &str) -> Option<usize> {
        self.tags.iter().position(|t| t == tag)
    }
}

impl Block {
    pub(super) fn loop_with(&self, tag: &str) -> Option<&Loop> {
        self.loops.iter().find(|l| l.column(tag).is_some())
    }
    pub(super) fn item(&self, tag: &str) -> String {
        if let Some(v) = self.items.get(tag) {
            return v.clone();
        }
        if let Some(l) = self.loop_with(tag) {
            if l.values.len() == l.tags.len() {
                return l.values[l.column(tag).unwrap()].clone();
            }
        }
        String::new()
    }
}
