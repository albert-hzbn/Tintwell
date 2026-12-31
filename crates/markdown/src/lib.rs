//! Takes Markdown apart into blocks that the editor can draw, and formulas into letters that look like them.

use extension::notebook::{Block, Picture, Run, Style};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// `picture` finds a picture that the text names.
pub fn blocks(text: &str, picture: impl Fn(&str) -> Option<Picture>) -> Vec<Block> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH;
    let mut page = Page::default();
    for event in Parser::new_ext(text, options) {
        page.take(event, &picture);
    }
    page.end_text();
    page.blocks
}

#[derive(Default)]
struct Page {
    blocks: Vec<Block>,
    runs: Vec<Run>,
    now: Run,
    style: Style,
    /// The number of the next item of each list that is open.
    lists: Vec<Option<u64>>,
    quotes: usize,
    mark: String,
    code: Option<String>,
    /// Comes line by line, and what a tag means may only be clear at its end.
    html: Option<String>,
    table: Option<Vec<Vec<Vec<Run>>>>,
    /// Inside a picture its name comes as text.
    in_picture: Option<(String, String)>,
}

impl Page {
    fn push(&mut self, text: &str) {
        if let Some((_, name)) = &mut self.in_picture {
            return name.push_str(text);
        }
        let run = Run { text: String::new(), ..self.now.clone() };
        match self.runs.last_mut() {
            Some(last) if Run { text: String::new(), ..last.clone() } == run => last.text.push_str(text),
            _ => self.runs.push(Run { text: text.to_owned(), ..run }),
        }
    }

    fn end_text(&mut self) {
        let mut runs = std::mem::take(&mut self.runs);
        if let Some(last) = runs.last_mut() {
            last.text.truncate(last.text.trim_end().len());
        }
        runs.retain(|run| !run.text.is_empty());
        if runs.is_empty() && self.mark.is_empty() {
            return;
        }
        let depth = (self.lists.len() + self.quotes.saturating_sub(1)).min(12) as u8;
        let style = if self.quotes > 0 && self.style == Style::Plain { Style::Quote } else { self.style };
        self.blocks.push(Block::Text { style, depth, mark: std::mem::take(&mut self.mark), runs });
    }

    fn take(&mut self, event: Event, picture: &impl Fn(&str) -> Option<Picture>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag, picture),
            Event::Text(text) => match &mut self.code {
                Some(code) => code.push_str(&text),
                None => self.push(&text),
            },
            Event::Code(text) => {
                self.now.code = true;
                self.push(&text);
                self.now.code = false;
            }
            Event::InlineMath(text) => self.math(&text),
            Event::DisplayMath(text) => {
                self.end_text();
                self.math(&text);
                let runs = std::mem::take(&mut self.runs);
                self.blocks.push(Block::Text { style: self.style, depth: 2, mark: String::new(), runs });
            }
            Event::SoftBreak => self.push(" "),
            Event::HardBreak => self.push("\n"),
            Event::Rule => self.blocks.push(Block::Rule),
            Event::TaskListMarker(is_done) => self.push(if is_done { "☑ " } else { "☐ " }),
            Event::InlineHtml(text) => {
                let tag = text.trim_matches(['<', '>', '/', ' ']).to_lowercase();
                let is_start = !text.starts_with("</");
                match tag.as_str() {
                    "br" => self.push("\n"),
                    "b" | "strong" => self.now.bold = is_start,
                    "i" | "em" => self.now.italic = is_start,
                    "code" | "tt" | "kbd" => self.now.code = is_start,
                    _ => {}
                }
            }
            Event::Html(text) => match &mut self.html {
                Some(html) => html.push_str(&text),
                None => self.push(&plain(&text)),
            },
            Event::FootnoteReference(name) => self.push(&format!("[{name}]")),
        }
    }

    fn math(&mut self, text: &str) {
        let was = std::mem::replace(&mut self.now.italic, true);
        self.push(&formula(text));
        self.now.italic = was;
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level, .. } => {
                self.end_text();
                self.style = Style::Heading(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
            }
            Tag::BlockQuote(_) => {
                self.end_text();
                self.quotes += 1;
            }
            Tag::CodeBlock(_) => {
                self.end_text();
                self.code = Some(String::new());
            }
            Tag::HtmlBlock => {
                self.end_text();
                self.html = Some(String::new());
            }
            Tag::List(first) => {
                self.end_text();
                self.lists.push(first);
            }
            Tag::Item => {
                self.end_text();
                self.mark = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}.", *number - 1)
                    }
                    _ => ["•", "◦", "▪"][self.lists.len().saturating_sub(1) % 3].to_owned(),
                };
            }
            Tag::Table(_) => {
                self.end_text();
                self.table = Some(vec![]);
            }
            Tag::TableHead | Tag::TableRow => self.table.iter_mut().for_each(|rows| rows.push(vec![])),
            Tag::Emphasis => self.now.italic = true,
            Tag::Strong => self.now.bold = true,
            Tag::Strikethrough => self.now.strike = true,
            Tag::Link { dest_url, .. } => self.now.link = dest_url.into_string(),
            Tag::Image { dest_url, .. } => self.in_picture = Some((dest_url.into_string(), String::new())),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd, picture: &impl Fn(&str) -> Option<Picture>) {
        match tag {
            TagEnd::Paragraph | TagEnd::Item => self.end_text(),
            TagEnd::HtmlBlock => {
                let html = self.html.take().unwrap_or_default();
                self.push(&plain(&html));
                self.end_text();
            }
            TagEnd::Heading(_) => {
                self.end_text();
                self.style = Style::Plain;
            }
            TagEnd::BlockQuote(_) => {
                self.end_text();
                self.quotes -= 1;
            }
            TagEnd::CodeBlock => {
                let text = self.code.take().unwrap_or_default();
                self.blocks.push(Block::Code { text: text.trim_end_matches('\n').to_owned() });
            }
            TagEnd::List(_) => {
                self.end_text();
                self.lists.pop();
            }
            TagEnd::TableCell => {
                let runs = std::mem::take(&mut self.runs);
                if let Some(row) = self.table.as_mut().and_then(|rows| rows.last_mut()) {
                    row.push(runs);
                }
            }
            TagEnd::Table => self.blocks.extend(self.table.take().map(Block::Table)),
            TagEnd::Emphasis => self.now.italic = false,
            TagEnd::Strong => self.now.bold = false,
            TagEnd::Strikethrough => self.now.strike = false,
            TagEnd::Link => self.now.link.clear(),
            TagEnd::Image => {
                let Some((from, name)) = self.in_picture.take() else { return };
                match picture(&from) {
                    Some(picture) => {
                        self.end_text();
                        self.blocks.push(Block::Picture(picture));
                    }
                    None => {
                        let was = std::mem::replace(&mut self.now.link, from);
                        let name = if name.is_empty() { "picture".into() } else { name };
                        self.push(&format!("[{name}]"));
                        self.now.link = was;
                    }
                }
            }
            _ => {}
        }
    }
}

/// The text in some HTML.
pub fn plain(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        rest = &rest[start..];
        let lower: String = rest.chars().take(8).collect::<String>().to_lowercase();
        // What is in these is not text.
        let skipped = ["<style", "<script", "<!--"].iter().position(|tag| lower.starts_with(tag));
        let close = skipped.map(|at| ["</style", "</script", "--"][at]);
        if let Some(end) = close.and_then(|close| rest[1..].find(close)) {
            rest = &rest[1 + end..];
        }
        if ["<br", "</p", "</tr", "</div", "</li", "</h"].iter().any(|tag| lower.starts_with(tag)) {
            text.push('\n');
        } else if lower.starts_with("</td") || lower.starts_with("</th") {
            text.push_str("  ");
        }
        rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
    }
    text.push_str(rest);
    for (name, letter) in [("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " "), ("&quot;", "\""), ("&#39;", "'")] {
        text = text.replace(name, letter);
    }
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    lines.join("\n").replace("&amp;", "&")
}

#[rustfmt::skip]
const LETTERS: &[(&str, &str)] = &[
    ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ϵ"), ("varepsilon", "ε"),
    ("zeta", "ζ"), ("eta", "η"), ("theta", "θ"), ("vartheta", "ϑ"), ("iota", "ι"), ("kappa", "κ"),
    ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("pi", "π"), ("rho", "ρ"), ("sigma", "σ"),
    ("tau", "τ"), ("upsilon", "υ"), ("phi", "ϕ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"),
    ("Gamma", "Γ"), ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"), ("Pi", "Π"), ("Sigma", "Σ"),
    ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"), ("hbar", "ℏ"), ("ell", "ℓ"), ("infty", "∞"), ("partial", "∂"),
    ("nabla", "∇"), ("sum", "∑"), ("prod", "∏"), ("int", "∫"), ("oint", "∮"), ("times", "×"), ("cdot", "·"),
    ("pm", "±"), ("mp", "∓"), ("div", "÷"), ("leq", "≤"), ("le", "≤"), ("geq", "≥"), ("ge", "≥"), ("neq", "≠"),
    ("ne", "≠"), ("approx", "≈"), ("sim", "∼"), ("equiv", "≡"), ("propto", "∝"), ("ll", "≪"), ("gg", "≫"),
    ("rightarrow", "→"), ("to", "→"), ("leftarrow", "←"), ("Rightarrow", "⇒"), ("Leftrightarrow", "⇔"),
    ("in", "∈"), ("notin", "∉"), ("subset", "⊂"), ("cup", "∪"), ("cap", "∩"), ("forall", "∀"), ("exists", "∃"),
    ("dagger", "†"), ("langle", "⟨"), ("rangle", "⟩"), ("dots", "…"), ("ldots", "…"), ("cdots", "⋯"),
    ("circ", "∘"), ("otimes", "⊗"), ("oplus", "⊕"), ("perp", "⊥"), ("parallel", "∥"), ("angle", "∠"),
    ("quad", "  "), ("qquad", "    "), ("left", ""), ("right", ""), ("big", ""), ("Big", ""), ("bigg", ""),
    ("displaystyle", ""), ("limits", ""), ("mathring", ""), ("AA", "Å"), ("mid", "|"), ("vert", "|"),
];

fn raised(letter: char) -> Option<char> {
    let from = "0123456789+-=()niabcdeghjklmoprstuvwxyzTABDEGHIJKLMNOPRUVW*";
    let to = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱᵃᵇᶜᵈᵉᵍʰʲᵏˡᵐᵒᵖʳˢᵗᵘᵛʷˣʸᶻᵀᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵁⱽᵂ*";
    from.chars().position(|c| c == letter).and_then(|at| to.chars().nth(at))
}

fn lowered(letter: char) -> Option<char> {
    let from = "0123456789+-=()aehijklmnoprstuvxβγρφχ";
    let to = "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓᵦᵧᵨᵩᵪ";
    from.chars().position(|c| c == letter).and_then(|at| to.chars().nth(at))
}

/// Writes a formula of TeX with letters as far as that is possible.
pub fn formula(tex: &str) -> String {
    let mut rest = tex.trim();
    let mut text = String::new();
    while !rest.is_empty() {
        text.push_str(&part(&mut rest, 0));
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The next letter, command or group.
fn part(rest: &mut &str, depth: usize) -> String {
    let Some(first) = rest.chars().next() else { return String::new() };
    *rest = &rest[first.len_utf8()..];
    if depth > 40 {
        return first.to_string();
    }
    match first {
        '{' => {
            let mut text = String::new();
            while !rest.is_empty() && !rest.starts_with('}') {
                text.push_str(&part(rest, depth + 1));
            }
            *rest = rest.strip_prefix('}').unwrap_or(rest);
            text
        }
        '}' => String::new(),
        '^' | '_' => {
            *rest = rest.trim_start();
            let content = part(rest, depth + 1);
            let small = if first == '^' { raised } else { lowered };
            match content.trim().chars().map(small).collect::<Option<String>>() {
                Some(small) => small,
                None if content.trim().chars().count() == 1 => format!("{first}{}", content.trim()),
                None => format!("{first}({})", content.trim()),
            }
        }
        '&' | '~' => " ".into(),
        '\\' => {
            let length = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
            if length == 0 {
                let sign = rest.chars().next();
                *rest = &rest[sign.map_or(0, char::len_utf8)..];
                return match sign {
                    Some('\\') => "; ".into(),
                    Some(',' | ';' | ':' | ' ' | '!') | None => " ".into(),
                    Some(sign) => sign.to_string(),
                };
            }
            let name = &rest[..length];
            *rest = &rest[length..];
            let group = |rest: &mut &str| {
                *rest = rest.trim_start();
                part(rest, depth + 1)
            };
            let accent = |sign: char, text: String| {
                let mut letters = text.chars();
                letters.next().map(|c| format!("{c}{sign}{}", letters.as_str())).unwrap_or_default()
            };
            let long = |text: String| if text.chars().count() > 1 { format!("({text})") } else { text };
            match name {
                "frac" | "dfrac" | "tfrac" => {
                    let (over, under) = (group(rest), group(rest));
                    format!("{}/{}", long(over), long(under))
                }
                "sqrt" => format!("√{}", long(group(rest))),
                "vec" => accent('\u{20d7}', group(rest)),
                "hat" => accent('\u{302}', group(rest)),
                "bar" | "overline" => accent('\u{304}', group(rest)),
                "dot" => accent('\u{307}', group(rest)),
                "ddot" => accent('\u{308}', group(rest)),
                "tilde" => accent('\u{303}', group(rest)),
                "text" | "mathrm" | "mathbf" | "mathit" | "mathcal" | "mathbb" | "mathsf" | "boldsymbol"
                | "bm" | "operatorname" | "textbf" | "textit" | "textrm" => group(rest),
                "begin" | "end" => {
                    group(rest);
                    String::new()
                }
                name => match LETTERS.iter().find(|(known, _)| *known == name) {
                    Some((_, letter)) => {
                        // These belong to what follows, and the space only ended the name.
                        if ["∂", "∇", "Δ", "δ", "Å"].contains(letter) {
                            *rest = rest.strip_prefix(' ').unwrap_or(rest);
                        }
                        (*letter).to_owned()
                    }
                    None => name.to_owned(),
                },
            }
        }
        letter => letter.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(block: &Block) -> String {
        match block {
            Block::Text { mark, runs, .. } => {
                mark.clone() + &runs.iter().map(|r| r.text.as_str()).collect::<String>()
            }
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn formulas_are_readable() {
        for (tex, letters) in [
            (r"E = mc^2", "E = mc²"),
            (
                r"\frac{\partial \phi}{\partial t} = -L \frac{\delta F}{\delta \phi}",
                "(∂ϕ)/(∂t) = -L (δF)/(δϕ)",
            ),
            (r"\sum_{i=1}^{N} x_i^2 \leq \sqrt{2}", "∑ᵢ₌₁ᴺ xᵢ² ≤ √2"),
            (r"\hat{H}\psi = E\psi", "H\u{302}ψ = Eψ"),
            (r"e^{-E/k_B T}", "e^(-E/k_B T)"),
            (r"\text{if } x \in A", "if x ∈ A"),
            (r"\", ""),
            ("{{{", ""),
        ] {
            assert_eq!(formula(tex), letters, "{tex}");
        }
        assert!(formula(&"{".repeat(100_000)).len() < 200_000);
    }

    #[test]
    fn blocks_of_all_kinds() {
        let words = "# Big *one*\nSome **bold** text with `code`,\nand [a link](https://a.b).\n\n- one\n- two\n  1. in\n     more\n\n> said\n\n```python\nx = 1\n\ny\n```\n| a | b |\n|---|---|\n| 1 | $x^2$ |\n\n---\n![plot](p.png) <b>so</b>\n\n<div>html &amp; so</div>\n\n$$\\alpha$$";
        let blocks = blocks(words, |_| None);
        let texts: Vec<_> = blocks.iter().map(text).collect();
        assert_eq!(
            texts[..6],
            ["Big one", "Some bold text with code, and a link.", "•one", "•two", "1.in more", "said"]
        );
        assert!(matches!(&blocks[0], Block::Text { style: Style::Heading(1), runs, .. } if runs[1].italic));
        assert!(
            matches!(&blocks[1], Block::Text { runs, .. } if runs[1].bold && runs[3].code && runs[5].link == "https://a.b")
        );
        assert!(matches!(&blocks[4], Block::Text { depth: 2, .. }));
        assert_eq!(blocks[6], Block::Code { text: "x = 1\n\ny".into() });
        assert!(matches!(&blocks[7], Block::Table(rows) if rows.len() == 2 && rows[1][1][0].text == "x²"));
        assert_eq!(blocks[8], Block::Rule);
        assert_eq!(texts[9..], ["[plot] so", "html & so", "α"]);
        let one = Picture { format: "png".into(), ..Default::default() };
        assert_eq!(super::blocks("![](a.png)", |_| Some(one.clone())), [Block::Picture(one)]);
    }

    #[test]
    fn hidden_remarks_stay_hidden() {
        let words = "One\n\n<!-- Please fill in\n\nthis form\n-->\n\nTwo <!-- not this --> three";
        let texts: Vec<_> = blocks(words, |_| None).iter().map(text).collect();
        assert_eq!(texts, ["One", "Two  three"]);
    }

    #[test]
    fn html_becomes_text() {
        let table = "<div><style>.a { b }</style><table><tr><th></th><th>a</th></tr><tr><td>0</td><td>&lt;1</td></tr></table></div>";
        assert_eq!(plain(table), "a\n0  <1");
        assert_eq!(plain("a < b"), "a");
        assert_eq!(plain("<script>x"), "x");
    }
}
