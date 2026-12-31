//! Menus, shortcuts and lists.

use app::commands::Entry;
use gpui::{KeyContext, Keystroke, Modifiers, MouseButton, MouseDownEvent, PlatformInput, point, px};
use testing::{TEXT, Test};

fn commands() -> impl Iterator<Item = (&'static str, gpui::SharedString, &'static str, Box<dyn gpui::Action>)>
{
    app::commands::menus().into_iter().flat_map(|m| m.entries).filter_map(|entry| match entry {
        Entry::Command { name, keys, context, action } => Some((name, keys, context, action)),
        Entry::Separator => None,
    })
}

#[test]
fn every_menu_entry_works_and_so_does_its_shortcut() {
    let mut t = Test::new("commands", "a.rs", "text\n");
    let contexts = [KeyContext::parse("Workspace").unwrap(), KeyContext::parse("Editor").unwrap()];
    let window = t.window;
    let mut count = 0;
    for (name, keys, _, action) in commands() {
        t.cx.update_window(window, |_, window, cx| {
            assert!(window.is_action_available(action.as_ref(), cx), "nothing handles {name}");
            let os = cx.platform_info().os;
            let typed: Vec<_> = keys.split(' ').map(|k| Keystroke::parse_with_os(k, os).unwrap()).collect();
            let keymap = cx.key_bindings();
            let (found, _) = keymap.borrow().bindings_for_input(&typed, &contexts);
            let first = found.first().unwrap_or_else(|| panic!("{keys} does nothing"));
            assert!(
                first.action().partial_eq(action.as_ref()),
                "{keys} runs {:?}, not {name}",
                first.action()
            );
        })
        .unwrap();
        count += 1;
    }
    println!("{count} commands");
}

#[test]
fn menus_by_keyboard_and_mouse() {
    let mut t = Test::new("menu", "a.txt", "b\na\n");
    t.keys("alt-e");
    assert_eq!(t.menu(), Some(("Edit", Some("Cut"))), "Undo and Redo are disabled, so they are skipped");
    t.keys("up right");
    assert_eq!(t.menu(), Some(("Selection", Some("Select All"))));
    t.keys("down enter");
    assert_eq!(t.menu(), None);
    assert_eq!(t.selected(), "b\n", "Select Line ran in the text");
    t.keys("f10 escape x");
    assert_eq!(t.text(), "xa\n", "the text has the focus back");

    t.click_at(52., 16.);
    assert_eq!(t.menu(), Some(("File", None)));
    t.event(PlatformInput::MouseMove(gpui::MouseMoveEvent {
        position: point(px(92.), px(16.)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    }));
    assert_eq!(t.menu().unwrap().0, "Edit");
    t.screenshot();
    // The first entry, Undo.
    t.click_at(120., 32. + 15.);
    assert_eq!((t.menu(), t.text().as_str()), (None, "b\na\n"));
    t.click_at(52., 16.);
    t.click_at(700., 300.);
    assert_eq!(t.menu(), None, "clicking elsewhere closes it");
}

#[test]
fn right_click_menu() {
    let mut t = Test::new("context-menu", "a.txt", "one two\n");
    let position = point(px(75.), px(TEXT + 10.));
    t.keys("ctrl-right");
    t.event(PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Right,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    }));
    assert_eq!(t.menu(), Some(("Context", None)));
    t.screenshot();
    t.keys("down down enter");
    assert_eq!(t.menu(), None);
    t.keys("ctrl-end ctrl-v");
    assert_eq!(t.text(), "one two\none two\n", "Copy without a selection copies the line");
}

#[test]
fn right_clicks_in_fields() {
    let mut t = Test::new("field-menu", "a.txt", "one two\n");
    t.set_clipboard("two");
    t.keys("ctrl-f");
    t.screenshot();
    // The field is above the bar with the path.
    t.choose(200., TEXT - 6., "Paste");
    t.screenshot();
    t.keys("enter escape");
    assert_eq!(t.selected(), "two", "the text was pasted into the field and found");
}

#[test]
fn palette_and_other_lists() {
    let mut t = Test::new("palette", "a.rs", "fn a() {}\nlast\n");
    std::fs::create_dir(t.folder.join("sub")).unwrap();
    std::fs::write(t.folder.join("sub/other.txt"), "other").unwrap();
    t.keys("ctrl-shift-p l i n e space c o m");
    assert_eq!(t.offered()[0], "Edit: Toggle Line Comment");
    t.screenshot();
    t.keys("enter");
    assert_eq!(t.text(), "// fn a() {}\nlast\n");
    t.keys("ctrl-/ ctrl-g 2 : 3 enter");
    assert_eq!((t.text().as_str(), t.position()), ("fn a() {}\nlast\n", (1, 2)));
    t.keys("ctrl-p");
    t.wait("the file list", |t| !t.offered().is_empty());
    assert_eq!(t.offered(), ["a.rs", "sub/other.txt"]);
    t.keys("o t h enter");
    assert_eq!(t.text(), "other");
    t.keys("ctrl-k m p y t h enter ctrl-/");
    assert_eq!(t.text(), "# other");
    t.keys("ctrl-shift-p escape x");
    assert_eq!(t.text(), "# xother");
}
