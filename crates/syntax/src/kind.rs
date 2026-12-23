//! The kinds of text that get a color each, and which grammar scopes belong to them.

use std::{cell::RefCell, collections::HashMap};

use syntect::parsing::{Scope, ScopeStack};

/// What a piece of text is, as far as colors are concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Plain,
    Comment,
    String,
    /// Characters with a special meaning in a string, and placeholders.
    Escape,
    Regex,
    Number,
    Constant,
    /// Words that control what happens, such as `if`.
    Keyword,
    /// Words that declare something, such as `const`, and built-in names and types.
    Storage,
    Function,
    Type,
    Variable,
    Tag,
    Attribute,
    Heading,
    Bold,
    Italic,
    Link,
    Inserted,
    Deleted,
}

/// Names that grammars give to text. Of several that fit, the longest counts.
const NAMES: &[(&str, Kind)] = &[
    // Code inside of strings and markup starts over.
    ("source", Kind::Plain),
    ("meta.interpolation", Kind::Plain),
    ("meta.template.expression", Kind::Plain),
    ("comment", Kind::Comment),
    ("string", Kind::String),
    ("string.regexp", Kind::Regex),
    ("constant", Kind::Constant),
    ("constant.character", Kind::Escape),
    ("constant.language", Kind::Storage),
    ("constant.numeric", Kind::Number),
    ("constant.other.color", Kind::Number),
    ("constant.other.placeholder", Kind::Escape),
    ("keyword", Kind::Keyword),
    ("keyword.declaration", Kind::Storage),
    ("keyword.operator", Kind::Plain),
    ("keyword.operator.logical.python", Kind::Keyword),
    ("keyword.operator.word", Kind::Keyword),
    ("keyword.operator.expression", Kind::Storage),
    ("keyword.operator.new", Kind::Storage),
    ("keyword.other.unit", Kind::Number),
    ("storage", Kind::Storage),
    ("entity.name", Kind::Type),
    ("entity.name.constant", Kind::Constant),
    ("entity.name.function", Kind::Function),
    ("entity.name.section", Kind::Heading),
    ("entity.name.tag", Kind::Tag),
    ("entity.other.attribute-name", Kind::Attribute),
    ("entity.other.inherited-class", Kind::Type),
    ("entity.other.pseudo", Kind::Attribute),
    ("support.class", Kind::Type),
    ("support.constant", Kind::Constant),
    ("support.function", Kind::Function),
    ("support.macro", Kind::Function),
    ("support.type", Kind::Type),
    ("support.type.property-name", Kind::Variable),
    ("variable", Kind::Variable),
    ("variable.annotation", Kind::Function),
    ("variable.function", Kind::Function),
    ("variable.language", Kind::Storage),
    ("markup.bold", Kind::Bold),
    ("markup.deleted", Kind::Deleted),
    ("markup.heading", Kind::Heading),
    ("markup.inserted", Kind::Inserted),
    ("markup.italic", Kind::Italic),
    ("markup.quote", Kind::Comment),
    ("markup.raw", Kind::String),
    ("markup.underline.link", Kind::Link),
    ("meta.diff.header", Kind::Heading),
    ("meta.diff.range", Kind::Function),
];

/// Around strings that are names of values, as in JSON.
const KEYS: &[&str] = &["meta.mapping.key", "meta.structure.dictionary.key"];

struct Names {
    names: Vec<(Scope, Kind)>,
    keys: Vec<Scope>,
    known: HashMap<Scope, Option<Kind>>,
}

thread_local! {
    static CACHE: RefCell<Names> = RefCell::new(Names {
        names: NAMES.iter().map(|(name, kind)| (scope(name), *kind)).collect(),
        keys: KEYS.iter().map(|name| scope(name)).collect(),
        known: HashMap::new(),
    });
}

fn scope(name: &str) -> Scope {
    Scope::new(name).expect("a valid scope")
}

impl Kind {
    /// The innermost name that means something decides.
    pub(crate) fn of(scopes: &ScopeStack) -> Kind {
        CACHE.with_borrow_mut(|Names { names, keys, known }| {
            let mut inner = scopes.scopes.iter().rev();
            let found = inner.find_map(|scope| {
                *known.entry(*scope).or_insert_with(|| {
                    let fits = names.iter().filter(|(name, _)| name.is_prefix_of(*scope));
                    fits.max_by_key(|(name, _)| name.len()).map(|(_, kind)| *kind)
                })
            });
            let kind = found.unwrap_or(Kind::Plain);
            let mut is_key =
                || inner.next().is_some_and(|around| keys.iter().any(|k| k.is_prefix_of(*around)));
            if kind == Kind::String && is_key() { Kind::Variable } else { kind }
        })
    }
}
