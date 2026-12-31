//! The window: everything that can be seen, and what connects it to files, hosts and programs.

mod blocks;
pub mod board;
pub mod clipboard;
pub mod commands;
pub(crate) mod context_menus;
pub mod editor_view;
pub mod file;
pub mod form;
pub mod git;
pub mod hosts;
mod icons;
pub mod kernel;
pub mod menu;
pub mod notebook;
pub mod picker;
pub mod preferences;
pub mod problem;
pub mod search;
pub mod search_panel;
mod settings;
mod shortcuts;
pub mod ssh;
pub mod terminal;
pub mod theme;
mod themes;
pub mod tree;
pub mod unsaved;
pub mod viewer;
pub mod workspace;

/// Binds a key within a part of the window. `secondary` means Cmd on macOS and Ctrl elsewhere.
fn bind(cx: &mut gpui::App, keys: &str, action: Box<dyn gpui::Action>, context: &str) {
    let context = gpui::KeyBindingContextPredicate::parse(context).expect("a valid context");
    let context = std::rc::Rc::new(context);
    // What a menu shows is bound last.
    for keys in shifted(keys).iter().map(String::as_str).chain([keys]) {
        let binding =
            gpui::KeyBinding::load(keys, action.boxed_clone(), Some(context.clone()), false, None, cx);
        cx.bind_keys([binding.expect("a valid key")]);
    }
}

/// The same keys as Linux and macOS report them, which say `ctrl-{` for Ctrl+Shift+[.
fn shifted(keys: &str) -> Option<String> {
    const PLAIN: &str = "`1234567890-=[]\\;',./";
    const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";
    let one = |chord: &str| {
        let key = chord.chars().last().filter(|_| chord.contains("shift-"))?;
        let modifiers = chord[..chord.len() - key.len_utf8()].strip_suffix('-')?;
        let shifted = SHIFTED.chars().nth(PLAIN.chars().position(|plain| plain == key)?)?;
        let others = modifiers.split('-').filter(|modifier| *modifier != "shift");
        Some(others.chain([shifted.to_string().as_str()]).collect::<Vec<_>>().join("-"))
    };
    let chords: Vec<_> = keys.split(' ').map(|chord| one(chord).ok_or(chord)).collect();
    chords.iter().any(Result::is_ok).then(|| {
        let chords = chords.into_iter().map(|chord| chord.unwrap_or_else(str::to_owned));
        chords.collect::<Vec<_>>().join(" ")
    })
}

pub fn bind_keys(cx: &mut gpui::App) {
    editor_view::bind_keys(cx);
    commands::bind_keys(cx);
    picker::bind_keys(cx);
    tree::bind_keys(cx);
    unsaved::bind_keys(cx);
    preferences::bind_keys(cx);
    viewer::bind_keys(cx);
    form::bind_keys(cx);
    board::bind_keys(cx);
    notebook::bind_keys(cx);
    workspace::find::bind_keys(cx);
    search_panel::bind_keys(cx);
    menu::bind_keys(cx);
    workspace::assistant::bind_keys(cx);
    shortcuts::bind_keys(cx);
}

#[cfg(test)]
mod tests {
    use super::shifted;

    #[test]
    fn symbols_with_shift_are_known_by_both_names() {
        assert_eq!(shifted("secondary-shift-["), Some("secondary-{".into()));
        assert_eq!(shifted("ctrl-k shift-alt--"), Some("ctrl-k alt-_".into()));
        for same in ["ctrl-shift-f", "ctrl-[", "shift-f1", "ctrl-shift-up", "ctrl-shift-pagedown"] {
            assert_eq!(shifted(same), None, "{same}");
        }
    }
}
