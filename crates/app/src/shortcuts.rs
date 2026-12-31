//! Shortcuts that the user chose for commands, from a JSON file with the names that the menus show:
//!
//! ```json
//! { "File: Save All": "Ctrl+Alt+S", "Fold": ["F7", "Ctrl+K F"], "Minimap": "" }
//! ```

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use gpui::{Action, App, Keystroke, SharedString};
use serde_json::{Map, Value};

use crate::{
    commands::{Entry, OUTSIDE_TERMINAL, default_menus, shortcut_text},
    context_menus::{TREE_MENU, default_tree_entries},
};

/// The menu and the name of a command.
type Name = (&'static str, &'static str);

/// What differs from the usual shortcuts.
#[derive(Default)]
pub(crate) struct Own {
    /// None are left for a command whose keys another one got.
    keys: HashMap<Name, Vec<SharedString>>,
    taken: HashSet<String>,
}

thread_local! {
    /// Windows are only drawn on one thread.
    static OWN: RefCell<Rc<Own>> = RefCell::default();
}

fn own() -> Rc<Own> {
    OWN.with_borrow(Rc::clone)
}

/// A command as it is without any changes.
pub(crate) struct Command {
    pub menu: &'static str,
    pub name: &'static str,
    pub keys: SharedString,
    context: &'static str,
    action: Box<dyn Action>,
}

impl Command {
    pub fn label(&self) -> String {
        label((self.menu, self.name))
    }

    /// The tree has shortcuts of its own, which may be the same as others elsewhere.
    fn is_in_tree(&self) -> bool {
        self.menu == TREE_MENU
    }
}

fn label((menu, name): Name) -> String {
    format!("{menu}: {}", name.trim_end_matches('…'))
}

/// Every command whose shortcut can be changed.
pub(crate) fn commands() -> Vec<Command> {
    let menus = default_menus().into_iter().map(|menu| (menu.name, menu.entries));
    let all = menus.chain([(TREE_MENU, default_tree_entries())]);
    let all = all.flat_map(|(menu, entries)| entries.into_iter().map(move |entry| (menu, entry)));
    let commands = all.filter_map(|(menu, entry)| match entry {
        Entry::Command { name, keys, context, action } => Some(Command { menu, name, keys, context, action }),
        Entry::Separator => None,
    });
    commands.collect()
}

/// Puts the keys that the user chose into the entries of a menu.
pub(crate) fn change(menu: &'static str, entries: &mut [Entry]) {
    let own = own();
    for entry in entries {
        if let Entry::Command { name, keys, .. } = entry
            && let Some(chosen) = own.keys.get(&(menu, *name))
        {
            *keys = chosen.first().cloned().unwrap_or_default();
        }
    }
}

/// The keys of a command now.
pub(crate) fn chosen(command: &Command) -> Vec<SharedString> {
    let usual = || if command.keys.is_empty() { vec![] } else { vec![command.keys.clone()] };
    own().keys.get(&(command.menu, command.name)).cloned().unwrap_or_else(usual)
}

/// Whether the file means this command by that name.
pub(crate) fn is_name_of(name: &str, command: &Command) -> bool {
    let commands = commands();
    find(&commands, name).is_some_and(|at| commands[at].label() == command.label())
}

/// Whether a second shortcut of a command still applies.
pub(crate) fn is_usual(keys: &str, action: &dyn Action) -> bool {
    let own = own();
    let keys = normal(keys);
    let is_changed = |command: &Command| {
        command.action.partial_eq(action) && own.keys.contains_key(&(command.menu, command.name))
    };
    own.keys.is_empty()
        || !own.taken.iter().any(|taken| meets(taken, &keys)) && !commands().iter().any(is_changed)
}

/// Uses these from now on, instead of those before.
pub(crate) fn use_own(own: Own, cx: &mut App) {
    OWN.set(Rc::new(own));
    cx.clear_key_bindings();
    crate::bind_keys(cx);
    if cfg!(target_os = "macos") {
        cx.set_menus(crate::menu::native_menus());
    }
}

/// Has to come after everything else, so that these win.
pub(crate) fn bind_keys(cx: &mut App) {
    let own = own();
    if own.keys.is_empty() {
        return;
    }
    for command in commands() {
        for keys in own.keys.get(&(command.menu, command.name)).into_iter().flatten().rev() {
            crate::bind(cx, keys, command.action.boxed_clone(), command.context);
            // Those of the text itself, such as Ctrl+Y, would come first there.
            if command.context == OUTSIDE_TERMINAL || command.context == "Workspace" {
                crate::bind(cx, keys, command.action.boxed_clone(), "Editor");
            }
        }
    }
}

/// Reads shortcuts as people write them, such as "Ctrl+K Ctrl+S" or "ctrl-k ctrl-s".
pub(crate) fn parse(text: &str) -> Result<SharedString, String> {
    let chords = text.split_whitespace().map(|chord| parse_chord(chord).ok_or(chord));
    match chords.collect::<Result<Vec<_>, _>>() {
        Ok(chords) if !chords.is_empty() => Ok(chords.join(" ").into()),
        Ok(_) => Err("No keys were given".into()),
        Err(chord) => Err(format!("\"{chord}\" is no shortcut. Write it like Ctrl+Alt+S")),
    }
}

fn parse_chord(chord: &str) -> Option<String> {
    let lower = chord.to_lowercase();
    // The last sign is the key, even if it is one that also separates.
    let last = lower.char_indices().next_back()?.0;
    let start = lower[..last].rfind(['+', '-']).map_or(0, |at| at + 1);
    let (before, key) = lower.split_at(start);
    let key = match key {
        "esc" => "escape",
        "del" => "delete",
        "ins" => "insert",
        "return" => "enter",
        "pgup" => "pageup",
        "pgdn" | "pgdown" => "pagedown",
        "↑" => "up",
        "↓" => "down",
        "←" => "left",
        "→" => "right",
        key => key,
    };
    const NAMED: [&str; 14] = [
        "escape", "delete", "insert", "enter", "pageup", "pagedown", "up", "down", "left", "right", "home",
        "end", "tab", "space",
    ];
    let is_function =
        key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n));
    if key.chars().count() != 1 && !NAMED.contains(&key) && key != "backspace" && !is_function {
        return None;
    }
    let mut modifiers = vec![];
    for part in before.split(['+', '-']).filter(|part| !part.is_empty()) {
        modifiers.push(match part {
            "ctrl" | "control" => "ctrl",
            "alt" | "option" => "alt",
            "shift" => "shift",
            "cmd" | "command" | "super" | "win" => "cmd",
            "secondary" => "secondary",
            _ => return None,
        });
    }
    let chord = modifiers.into_iter().chain([key]).collect::<Vec<_>>().join("-");
    Keystroke::parse_with_os(&chord, gpui::OperatingSystem::Linux).ok().map(|_| chord)
}

/// The same text for keys that are the same.
fn normal(keys: &str) -> String {
    let shifted = crate::shifted(keys);
    let keys = shifted.as_deref().unwrap_or(keys);
    let one = |chord: &str| {
        let last = chord.char_indices().next_back().map_or(0, |(at, _)| at);
        let (before, key) = chord.split_at(chord[..last].rfind('-').map_or(0, |at| at + 1));
        let main = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
        let modifiers = before.split('-').filter(|part| !part.is_empty());
        let mut modifiers: Vec<_> =
            modifiers.map(|part| if part == "secondary" { main } else { part }).collect();
        modifiers.sort_unstable();
        modifiers.dedup();
        modifiers.into_iter().chain([key]).collect::<Vec<_>>().join("-")
    };
    keys.split(' ').map(one).collect::<Vec<_>>().join(" ")
}

/// Whether one of these is the other, or the start of it.
fn meets(one: &str, other: &str) -> bool {
    let (short, long) = if one.len() < other.len() { (one, other) } else { (other, one) };
    long.strip_prefix(short).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// Whether pressing this could also be typing.
fn is_typing(keys: &str, is_in_tree: bool) -> bool {
    let first = keys.split(' ').next().unwrap_or_default();
    let (modifiers, key) = first.rsplit_once('-').unwrap_or(("", first));
    let is_function = key.len() > 1 && key.starts_with('f');
    let is_for_tree = is_in_tree && matches!(key, "delete" | "backspace" | "insert");
    !is_function && !is_for_tree && matches!(modifiers, "" | "shift")
}

fn find(commands: &[Command], wanted: &str) -> Option<usize> {
    let wanted = wanted.trim().trim_end_matches('…').to_lowercase();
    // A name without its menu is enough, and those in the menu bar come first.
    let is_name = |command: &Command| command.name.trim_end_matches('…').to_lowercase() == wanted;
    let at = commands.iter().position(|command| command.label().to_lowercase() == wanted);
    at.or_else(|| commands.iter().position(is_name))
}

/// Understands the file, and says what is wrong with it. What is wrong is left out.
pub(crate) fn read(json: &Map<String, Value>) -> (Own, Vec<String>) {
    let commands = commands();
    let mut problems = vec![];
    let mut chosen: Vec<(usize, Vec<SharedString>)> = vec![];
    for (name, value) in json {
        let Some(index) = find(&commands, name) else {
            problems.push(format!("There is no command \"{name}\"."));
            continue;
        };
        let texts: Option<Vec<_>> = match value {
            Value::String(text) => Some(vec![text.as_str()]),
            Value::Array(all) => all.iter().map(Value::as_str).collect(),
            _ => None,
        };
        let Some(texts) = texts else {
            problems.push(format!("\"{name}\" needs keys such as \"Ctrl+Alt+S\"."));
            continue;
        };
        let mut all = vec![];
        for text in texts.into_iter().filter(|text| !text.trim().is_empty()) {
            match parse(text) {
                Ok(keys) if is_typing(&keys, commands[index].is_in_tree()) => {
                    problems.push(format!("{name}: {} is needed for typing.", shortcut_text(&keys)));
                }
                Ok(keys) => all.push(keys),
                Err(error) => problems.push(format!("{name}: {error}.")),
            }
        }
        // A mistake does not take away the usual one.
        if !all.is_empty()
            || value.as_str().is_some_and(|text| text.trim().is_empty())
            || *value == Value::Array(vec![])
        {
            chosen.retain(|(other, _)| *other != index);
            chosen.push((index, all));
        }
    }
    // Two shortcuts that begin alike would make one of them wait or never work.
    let mut accepted: Vec<(usize, Vec<SharedString>)> = vec![];
    for (index, all) in &chosen {
        let command = &commands[*index];
        let clash = all.iter().find_map(|keys| {
            let own = normal(keys);
            let given =
                accepted.iter().flat_map(|(other, all)| all.iter().map(|keys| (*other, keys.clone())));
            let usual = commands.iter().enumerate().filter(|(other, _)| {
                // Whoever has the same keys only as a default gives them away.
                chosen.iter().all(|(changed, _)| changed != other)
            });
            let usual = usual.map(|(other, command)| (other, command.keys.clone()));
            let usual = usual.filter(|(_, keys)| normal(keys) != own);
            let mut others = given.chain(usual).filter(|(other, keys)| {
                !keys.is_empty() && commands[*other].is_in_tree() == command.is_in_tree()
            });
            let (other, theirs) = others.find(|(_, theirs)| meets(&normal(theirs), &own))?;
            Some(format!(
                "{}: {} does not go with {} of {}.",
                command.label(),
                shortcut_text(keys),
                shortcut_text(&theirs),
                commands[other].label()
            ))
        });
        match clash {
            Some(problem) => problems.push(problem),
            None => accepted.push((*index, all.clone())),
        }
    }
    let mut own = Own::default();
    for (index, all) in &accepted {
        let command = &commands[*index];
        let taken: Vec<_> = all.iter().map(|keys| normal(keys)).collect();
        for (other, loser) in commands.iter().enumerate() {
            let is_other = accepted.iter().all(|(index, _)| *index != other);
            if is_other && loser.is_in_tree() == command.is_in_tree() && taken.contains(&normal(&loser.keys))
            {
                own.keys.insert((loser.menu, loser.name), vec![]);
            }
        }
        if !command.is_in_tree() {
            own.taken.extend(taken);
        }
        own.keys.insert((command.menu, command.name), all.clone());
    }
    (own, problems)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn of(json: Value) -> (Vec<(String, Vec<String>)>, Vec<String>) {
        let (own, problems) = read(json.as_object().unwrap());
        let text = |keys: &Vec<SharedString>| keys.iter().map(|keys| shortcut_text(keys)).collect();
        let mut all: Vec<_> = own.keys.iter().map(|(name, keys)| (label(*name), text(keys))).collect();
        all.sort();
        (all, problems)
    }

    #[test]
    fn shortcuts_are_read_as_people_write_them() {
        for (text, keys) in [
            ("Ctrl+K Ctrl+S", "ctrl-k ctrl-s"),
            ("ctrl-alt-+", "ctrl-alt-+"),
            ("Ctrl++", "ctrl-+"),
            ("ctrl--", "ctrl--"),
            ("Alt+PgUp", "alt-pageup"),
            ("F12", "f12"),
            ("Ctrl+Ä", "ctrl-ä"),
            ("shift+esc", "shift-escape"),
        ] {
            assert_eq!(parse(text).as_deref(), Ok(keys), "{text}");
        }
        for text in ["", "Crtl+S", "f99", "ctrl+save", "ctrl++s+"] {
            assert!(parse(text).is_err(), "{text}");
        }
        assert_eq!(normal("shift-ctrl-["), normal("ctrl-shift-["));
        assert_eq!(normal("ctrl-shift-["), normal("ctrl-{"));
    }

    #[test]
    fn a_name_without_two_meanings_finds_its_command() {
        let commands = commands();
        let name = |text| find(&commands, text).map(|at| commands[at].label());
        assert_eq!(name("file: save as…").as_deref(), Some("File: Save As"));
        assert_eq!(name("Save As").as_deref(), Some("File: Save As"));
        assert_eq!(name("Copy").as_deref(), Some("Edit: Copy"));
        assert_eq!(name("File Tree: Copy").as_deref(), Some("File Tree: Copy"));
        assert_eq!(name("Rename").as_deref(), Some("File Tree: Rename"));
        assert_eq!(name("Nothing"), None);
        let mut labels: Vec<_> = commands.iter().map(Command::label).collect();
        labels.sort();
        labels.dedup();
        assert_eq!(labels.len(), commands.len());
    }

    #[test]
    fn who_had_the_keys_before_loses_them() {
        if cfg!(target_os = "macos") {
            return;
        }
        let (own, problems) = of(json!({ "Fold": ["ctrl+d", "F7"], "Minimap": "", "Rename": "ctrl+d" }));
        let list = |keys: &[&str]| keys.iter().map(|keys| (*keys).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            own,
            [
                ("File Tree: Rename".to_owned(), list(&["Ctrl+D"])),
                ("Selection: Add Next Occurrence".to_owned(), vec![]),
                ("View: Fold".to_owned(), list(&["Ctrl+D", "F7"])),
                ("View: Minimap".to_owned(), vec![]),
            ]
        );
        assert_eq!(problems, [] as [&str; 0]);
        // Two that change places.
        let (own, problems) = of(json!({ "Save": "ctrl+o", "Open File": "ctrl+s" }));
        assert_eq!((own.len(), problems.len()), (2, 0));
    }

    #[test]
    fn mistakes_are_named_and_change_nothing() {
        if cfg!(target_os = "macos") {
            return;
        }
        for (json, problem) in [
            (json!({ "Sav": "ctrl+e" }), "There is no command \"Sav\"."),
            (json!({ "Save": 5 }), "\"Save\" needs keys such as \"Ctrl+Alt+S\"."),
            (json!({ "Save": "Crtl+S" }), "Save: \"Crtl+S\" is no shortcut. Write it like Ctrl+Alt+S."),
            (json!({ "Save": "shift+a" }), "Save: Shift+A is needed for typing."),
            (json!({ "Save": "ctrl+k" }), "does not go with Ctrl+K Ctrl+N of File: New from Extension"),
            (
                json!({ "Save": "ctrl+n x" }),
                "File: Save: Ctrl+N X does not go with Ctrl+N of File: New File.",
            ),
        ] {
            let (own, problems) = of(json);
            assert!(own.is_empty() && problems.len() == 1 && problems[0].contains(problem), "{problems:?}");
        }
        let (own, problems) = of(json!({ "Fold": "f7", "Unfold": "f7" }));
        assert_eq!(
            (own.len(), problems),
            (1, vec!["View: Unfold: F7 does not go with F7 of View: Fold.".into()])
        );
    }
}
