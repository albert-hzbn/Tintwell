//! What helps to find one's way: the minimap, the headers of blocks, the bar with the path, Zen Mode, the
//! status bar, and what was open last time.

use testing::{TEXT, TOP, Test, WIDTH};

/// Blocks of 21 lines, whose first lines have the numbers 0, 21, 42 and so on.
fn long_code() -> String {
    let block = |i: usize| {
        let lines =
            (0..18).map(|n| format!("        let value_{n} = compute(input, \"text\", {n}); // why\n"));
        format!("impl Part{i} {{\n    fn run(&self) {{\n{}    }}\n", lines.collect::<String>())
    };
    (0..40).map(block).map(|block| block + "}\n").collect::<Vec<_>>().join("")
}

fn use_settings(t: &mut Test, settings: &str) {
    let place = t.folder.join("settings.json");
    std::fs::write(&place, settings).unwrap();
    t.change(|w, _, cx| w.use_settings(place, cx));
    t.draw();
}

fn path(t: &mut Test) -> Vec<String> {
    t.change(|w, _, cx| w.path_bar(cx))
}

#[test]
fn headers_stay_and_lead_to_their_blocks() {
    let mut t = Test::new("headers", "a.rs", &long_code());
    t.keys("ctrl-g 3 0 enter");
    let before = t.first_line();
    assert_eq!(path(&mut t), ["a.rs", "impl Part1", "fn run(&self)"]);
    let by = 30 - before;
    t.wheel((300., TEXT + 100.), -22. * by as f32, false);
    assert_eq!(t.first_line(), 30);
    t.screenshot();
    // The second header is the function. Its line is shown below what is still above it.
    t.click_at(300., TEXT + 33.);
    assert_eq!(t.position(), (23, 0));
    assert_eq!(t.first_line(), 22, "the cursor is not under a header");
    // Without them, a click there is about the text.
    t.keys("ctrl-k shift-h");
    t.wheel((300., TEXT + 100.), -22. * 8., false);
    t.click_at(300., TEXT + 33.);
    assert_eq!(t.position().0, 31);
}

#[test]
fn the_minimap_moves_the_view() {
    let mut t = Test::new("minimap", "a.rs", &long_code());
    t.draw();
    let with = t.screenshot();
    let x = WIDTH - 60.;
    // The picture is larger than the view, and a click goes to what is shown there.
    t.click_at(x, TEXT + 250.);
    let first = t.first_line();
    assert!((80..100).contains(&first), "{first}");
    assert_eq!(t.position(), (0, 0), "the cursor stays");
    t.drag((x, TEXT + 60.), (x, TEXT + 370.), 1);
    assert!(t.first_line() > 800, "{}", t.first_line());
    t.keys("ctrl-home ctrl-k shift-m");
    assert_ne!(t.screenshot(), with);
    t.click_at(x, TEXT + 250.);
    assert_eq!(t.position().0, 11, "now there is text");
    // Short texts need none.
    let mut t = Test::new("no-minimap", "a.rs", "fn main() {}\n");
    let before = t.screenshot();
    t.keys("ctrl-k shift-m");
    assert!(t.screenshot() == before);
}

#[test]
fn the_view_ends_and_keeps_lines_around_the_cursor() {
    let mut t = Test::new("margins", "a.txt", &"line\n".repeat(200));
    use_settings(&mut t, r#"{ "editor.cursorSurroundingLines": 4, "editor.scrollBeyondLastLine": false }"#);
    t.wheel((300., TEXT + 100.), -100_000., false);
    let end = t.first_line();
    assert!((180..190).contains(&end), "the last lines fill the view: {end}");
    t.keys("ctrl-g 5 0 enter ctrl-g 2 0 enter");
    assert_eq!((t.position().0, t.first_line()), (19, 15));
}

#[test]
fn the_cursor_blinks_only_if_that_is_wanted() {
    let mut t = Test::new("blinking", "a.txt", "one\n");
    let pause = |t: &mut Test| {
        t.cx.advance_clock(std::time::Duration::from_millis(600));
        t.screenshot()
    };
    // Nothing blinks in a window that is behind others.
    t.change(|_, window, _| window.activate_window());
    let before = t.screenshot();
    assert!(pause(&mut t) == before);
    use_settings(&mut t, r#"{ "editor.cursorBlinking": "blink" }"#);
    let shown = t.screenshot();
    let seen: Vec<_> = (0..4).map(|_| pause(&mut t) == shown).collect();
    assert!(seen.contains(&true) && seen.contains(&false), "{seen:?}");
}

#[test]
fn zen_mode_shows_only_the_text() {
    let mut t = Test::new("zen", "a.rs", &long_code());
    let folder = t.folder.clone();
    t.change(|w, window, cx| w.open_folder(&folder, window, cx));
    t.wait("the tree", |t| !t.tree().is_empty());
    t.screenshot();
    t.keys("ctrl-k z");
    t.screenshot();
    assert!(t.tree().is_empty());
    assert_eq!(t.notices(), ["Zen Mode. Ctrl+K Z leaves it."]);
    t.keys("x");
    assert!(t.text().starts_with('x'), "the text has the keyboard");
    t.keys("ctrl-k z");
    assert!(!t.tree().is_empty() && t.notices().is_empty());
}

#[test]
fn the_path_leads_to_folders_and_the_status_bar_to_commands() {
    let mut t = Test::new("path", "a.txt", "one\n");
    std::fs::create_dir(t.folder.join("sub")).unwrap();
    std::fs::write(t.folder.join("sub/b.rs"), "fn b() {\n    c();\n}\n").unwrap();
    t.open("sub/b.rs");
    t.keys("down");
    assert_eq!(path(&mut t), ["sub", "b.rs", "fn b()"]);
    t.click_at(20., TOP + 13.);
    t.wait("the tree", |t| t.tree().iter().any(|line| line.contains("sub")));
    t.keys("escape ctrl-k shift-e");
    t.screenshot();
    // The tree is on the right now, so the text starts at the left edge.
    t.click_at(120., TEXT + 11.);
    assert_eq!(t.position().0, 0);
    // The path takes no room when it is not wanted.
    t.keys("ctrl-k shift-b");
    t.click_at(120., TOP + 33.);
    assert_eq!(t.position().0, 1);
    t.keys("ctrl-k shift-t");
    assert_eq!(t.offered()[..2], ["Spaces: 2", "Spaces: 3"]);
    t.type_text("tabs: 8");
    t.keys("enter home tab");
    assert_eq!(t.text(), "fn b() {\n    \tc();\n}\n");
}

#[test]
fn what_was_open_comes_back() {
    let mut t = Test::new("session", "a.txt", "one\ntwo\nthree\n");
    let folder = t.folder.clone();
    let file = folder.join("data/session.json");
    std::fs::write(folder.join("b.txt"), "b\n").unwrap();
    let place = file.clone();
    t.change(|w, window, cx| w.use_session(place, true, window, cx));
    t.change(|w, window, cx| w.open_folder(&folder, window, cx));
    t.open("b.txt");
    t.keys("ctrl-n ctrl-pagedown down right");
    assert_eq!((t.titles().len(), t.position()), (3, (1, 1)));
    t.cx.advance_clock(std::time::Duration::from_secs(2));
    t.draw();
    t.wait("the file", |_| file.exists());

    // While the first window is open, another one starts with nothing.
    let mut other = Test::new("session-other", "c.txt", "");
    let place = file.clone();
    other.change(|w, window, cx| w.use_session(place, true, window, cx));
    assert_eq!(other.titles(), ["c.txt"]);

    let kept = folder.join("data/kept.json");
    std::fs::copy(&file, &kept).unwrap();
    std::fs::remove_file(folder.join("b.txt")).unwrap();
    let mut next = Test::new("session-next", "c.txt", "");
    next.keys("ctrl-w");
    next.change(|w, window, cx| w.use_session(kept.clone(), true, window, cx));
    next.wait("the tree", |t| !t.tree().is_empty());
    assert_eq!(next.titles(), ["a.txt"], "one file is gone, and the new text had no place");
    assert_eq!((next.position(), next.notices().len()), ((1, 1), 0));

    let mut off = Test::new("session-off", "c.txt", "");
    use_settings(&mut off, r#"{ "window.restoreWindows": "none" }"#);
    std::fs::copy(&kept, folder.join("data/off.json")).unwrap();
    off.change(|w, window, cx| w.use_session(folder.join("data/off.json"), true, window, cx));
    assert_eq!(off.titles(), ["c.txt"]);
}

/// Pictures with everything, to look at with `SCREENSHOTS`.
#[test]
fn a_look_at_the_window() {
    let code = include_str!("../../src/theme/own.rs");
    let mut t = Test::new("gallery", "theme.rs", code);
    let rest =
        ["README.md", "Cargo.toml", "Cargo.lock", "run.sh", "logo.png", "POSCAR", "table.csv", "notes.txt"];
    rest.iter().for_each(|name| std::fs::write(t.folder.join(name), "text\n").unwrap());
    std::fs::create_dir(t.folder.join("src")).unwrap();
    let font = std::env::var("WINDOW_FONT").unwrap_or_default();
    let folder = t.folder.clone();
    t.change(|w, _, _| w.remember_recent_in(folder.join("recent.json")));
    t.change(|w, window, cx| w.open_folder(&folder, window, cx));
    t.wait("the tree", |t| !t.tree().is_empty());
    t.open("README.md");
    t.keys("x ctrl-pagedown ctrl-g 5 0 enter");
    for theme in ["Tintwell Dark", "Tintwell Light", "Tintwell Dusk"] {
        use_settings(
            &mut t,
            &format!(r#"{{ "workbench.colorTheme": "{theme}", "window.fontFamily": "{font}" }}"#),
        );
        t.screenshot();
    }
    t.keys("ctrl-, tab tab");
    t.screenshot();
    t.keys("tab");
    t.screenshot();
    t.keys("tab");
    t.screenshot();
    t.keys("escape ctrl-n");
    t.screenshot();
    t.keys("alt-v");
    t.screenshot();
    t.keys("escape ctrl-p");
    t.wait("the files", |t| t.browsing());
    t.screenshot();
}

#[test]
fn the_start_page_lists_recent_files_if_there_is_room() {
    let mut t = Test::new("recent", "a.txt", "one\n");
    let folder = t.folder.clone();
    t.change(|w, _, _| w.remember_recent_in(folder.join("recent.json")));
    std::fs::write(folder.join("b.txt"), "b\n").unwrap();
    t.open("b.txt");
    t.keys("ctrl-w ctrl-n");
    let large = t.screenshot();
    use_settings(&mut t, r#"{ "window.fontSize": 10 }"#);
    assert_ne!(t.screenshot(), large);
    t.click_at(520., 278.);
    assert!(t.titles().contains(&"b.txt".to_owned()), "{:?}", t.titles());
}
