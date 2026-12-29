//! Colors, themes, zoom and the settings dialog.

use testing::{TEXT, Test};

#[test]
fn programs_have_colors() {
    let code = "/// Says hello.\nfn main() {\n    let name = \"world\";\n    if name.len() > 3 {\n\t\tprintln!(\"hello, {name}\\n\");\n    }\n}\n";
    let mut t = Test::new("colors", "main.rs", code);
    let has = |t: &mut Test, kind| {
        let color = app::theme::syntax(kind);
        let image = t.screenshot();
        let near = |p: &image::Rgba<u8>| {
            let wanted = [color.r, color.g, color.b];
            wanted.iter().zip(p.0).all(|(w, p)| ((w * 255.).round() as i32 - p as i32).abs() <= 6)
        };
        image.pixels().filter(|p| near(p)).count() > 5
    };
    use syntax::Kind::*;
    for kind in [Comment, String, Escape, Keyword, Storage, Function, Number] {
        assert!(has(&mut t, kind), "nothing looks like {kind:?}");
    }
    // Everything becomes a comment while typing.
    t.keys("ctrl-home / *");
    assert!(has(&mut t, Comment) && !has(&mut t, String) && !has(&mut t, Keyword));
    t.keys("ctrl-z");
    assert!(has(&mut t, Keyword));
}

#[test]
fn zoom_and_view_settings() {
    let mut t = Test::new("view", "a.txt", &"text\n".repeat(50));
    t.keys("ctrl-= ctrl-= ctrl-= ctrl-= ctrl-= ctrl-k n ctrl-k b");
    t.screenshot();
    // Five steps make a line 32 pixels high, and without numbers text starts at the left.
    t.click_at(6., TEXT + 40.);
    assert_eq!(t.position(), (1, 0));
    t.keys("ctrl-0");
    t.click_at(6., TEXT + 50.);
    assert_eq!(t.position(), (2, 0));
}

#[test]
fn choosing_a_theme() {
    let code =
        "// Greets.\nfn main() {\n    let name = \"world\";\n    println!(\"hello, {name}\", 42);\n}\n";
    let mut t = Test::new("theme", "main.rs", code);
    let settings = t.folder.join("settings.json");
    std::fs::write(&settings, r#"{ "other": 1 }"#).unwrap();
    t.change(|w, _, cx| w.use_settings(settings.clone(), cx));
    let background = |t: &mut Test| {
        let image = t.screenshot();
        let [r, g, b, _] = image.get_pixel(image.width() - 40, image.height() - 80).0;
        (r as u32) << 16 | (g as u32) << 8 | b as u32
    };
    let own = background(&mut t);
    t.keys("ctrl-k ctrl-t");
    assert_eq!(t.offered().len(), 22);
    t.type_text("solarized light");
    assert_eq!(background(&mut t), 0xfdf6e3, "the selected one shows at once");
    t.keys("escape");
    assert_eq!(background(&mut t), own, "it was only tried out");
    t.keys("ctrl-k ctrl-t");
    t.type_text("quiet");
    t.click_at(20., 480.);
    assert_eq!(background(&mut t), own, "a click elsewhere cancels too");
    t.keys("ctrl-k ctrl-t");
    t.type_text("light modern");
    t.keys("enter");
    assert_eq!(background(&mut t), 0xffffff);
    let saved: serde_json::Value = serde_json::from_str(&t.on_disk("settings.json")).unwrap();
    assert_eq!(saved, serde_json::json!({ "other": 1, "workbench.colorTheme": "Light Modern" }));
    // The next start, on another thread as in another process.
    app::theme::set_current(app::theme::find("Monokai").unwrap());
    t.change(|w, _, cx| w.use_settings(settings, cx));
    assert_eq!(app::theme::current().id, "Light Modern");
}

/// Shows every theme with the tree, a selection and a terminal. Useful with `SCREENSHOTS`.
#[test]
fn all_themes_draw() {
    let code =
        "// Greets.\nfn main() {\n    let name = \"world\";\n    println!(\"hello, {name}\", 42);\n}\n";
    let mut t = Test::new("themes", "main.rs", code);
    t.use_plain_shell();
    let (window, workspace, folder) = (t.window, t.workspace.clone(), t.folder.clone());
    t.cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |w, cx| w.open_folder(&folder, window, cx));
    })
    .unwrap();
    t.wait("the tree", |t| !t.tree().is_empty());
    t.keys("ctrl-shift-`");
    t.type_text("printf '\\033[31mred \\033[32mgreen \\033[34mblue \\033[0mplain\\n'");
    t.keys("enter");
    t.wait("the output", |t| t.screen().contains("red green blue plain"));
    t.keys("ctrl-shift-e down enter ctrl-home down shift-end");
    for theme in app::theme::all() {
        app::theme::set_current(theme);
        t.name = theme.id.into();
        t.screenshot();
    }
}

#[test]
fn settings_in_a_dialog() {
    let mut t = Test::new("settings", "a.txt", "\tone\n");
    let settings = t.folder.join("settings.json");
    std::fs::write(&settings, r#"{ "other": 1, "editor.fontSize": 16 }"#).unwrap();
    // An extension to add, as if it came with the editor.
    let shipped = t.folder.join("shipped/one");
    std::fs::create_dir_all(&shipped).unwrap();
    let manifest = serde_json::json!({
        "id": "one", "name": "One", "version": "1", "description": "Opens abc", "program": "run",
        "protocol": extension::PROTOCOL, "opens": ["abc"]
    });
    std::fs::write(shipped.join("extension.json"), manifest.to_string()).unwrap();
    std::fs::write(shipped.join(format!("run{}", std::env::consts::EXE_SUFFIX)), "").unwrap();
    let store = extension::Store::new(t.folder.join("added"), t.folder.join("shipped"));
    let (workspace, used) = (t.workspace.clone(), store.clone());
    let window = t.window;
    t.cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |w, cx| {
            w.use_settings(settings.clone(), cx);
            w.use_extensions(used, window, cx);
        })
    })
    .unwrap();
    let saved = |t: &Test, name: &str| -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(&t.on_disk("settings.json")).unwrap()[name].take()
    };
    let labels = |t: &mut Test| {
        let workspace = t.workspace.clone();
        t.cx.update(|cx| workspace.read(cx).preferences().expect("the dialog is open").read(cx).labels())
    };
    assert_eq!(app::theme::font_size(), 16.);

    // Fonts. What is chosen counts at once and is remembered.
    t.keys("ctrl-,");
    let fonts = labels(&mut t);
    assert_eq!(fonts[..4], ["Text size", "Interface size", "Line height", "Standard font and sizes"]);
    assert!(fonts.iter().any(|name| name == app::theme::FONT), "{fonts:?}");
    let before = t.screenshot();
    t.keys("right right left down right right");
    assert_eq!((app::theme::font_size(), app::theme::window_font_size()), (17., 16.));
    assert_eq!((saved(&t, "editor.fontSize"), saved(&t, "window.fontSize")), (17.0.into(), 16.0.into()));
    assert_eq!(saved(&t, "other"), 1);
    assert_ne!(t.screenshot(), before);
    t.keys("down right");
    assert_eq!(saved(&t, "editor.lineHeight"), 1.6);
    t.keys("down enter");
    assert_eq!((app::theme::font_size(), app::theme::window_font_size()), (15., 14.));
    assert_eq!(saved(&t, "editor.lineHeight"), 0, "that of the editor");

    // The font around the text, and back to that of the system.
    t.keys("tab");
    assert_eq!(labels(&mut t)[0], "That of the system");
    t.keys("down enter");
    assert_eq!(saved(&t, "window.fontFamily"), labels(&mut t)[1].as_str());
    t.keys("up enter");
    assert_eq!(saved(&t, "window.fontFamily"), "");

    // Themes.
    t.keys("tab");
    assert_eq!(labels(&mut t).len(), 22);
    t.keys("down enter");
    assert_eq!(saved(&t, "workbench.colorTheme"), app::theme::current().id);

    // The window: the status bar, the path above the text, and the side of the tree.
    t.keys("tab left down space down down space");
    assert_eq!(saved(&t, "workbench.statusBar.visible"), false);
    assert_eq!(saved(&t, "breadcrumbs.enabled"), false);
    assert_eq!(saved(&t, "workbench.sideBar.location"), "right");
    // Line numbers and more.
    t.keys("tab space down space");
    assert_eq!(saved(&t, "editor.lineNumbers"), "off");
    assert_eq!(saved(&t, "editor.wordWrap"), "on");
    t.screenshot();
    // The last three: the cursor, the ruler, and the lines around the cursor.
    for _ in 0..20 {
        t.keys("down");
    }
    t.keys("right up right right up right");
    assert_eq!(saved(&t, "editor.cursorSurroundingLines"), 1);
    assert_eq!(saved(&t, "editor.cursorStyle"), "block");
    assert_eq!(saved(&t, "editor.rulers"), serde_json::json!([85]));
    // Typing and saving.
    t.keys("tab enter down left left");
    assert_eq!(saved(&t, "files.autoSave"), "afterDelay");
    assert_eq!(saved(&t, "editor.tabSize"), 2);
    t.screenshot();
    t.keys("up left");
    assert_eq!(saved(&t, "files.autoSave"), "off");
    // Commands wait, and typing does not reach the text.
    t.keys("ctrl-w x");
    assert_eq!((t.titles(), t.text().as_str()), (vec!["a.txt".to_owned()], "\tone\n"));

    // Extensions.
    t.keys("tab");
    assert_eq!(labels(&mut t), ["One", "Add from a folder…"]);
    t.keys("enter");
    t.wait("the extension", |_| store.get("one").unwrap().is_usable());
    t.draw();
    t.screenshot();
    t.keys("enter");
    assert!(!store.get("one").unwrap().is_usable());

    // The rest is in files. One that is saved by hand counts at once too.
    t.keys("tab down down down enter");
    assert!(t.text().contains("editor.tabSize"), "{}", t.text());
    t.keys("ctrl-a delete");
    t.type_text(r#"{ "editor.fontSize": 20 }"#);
    t.keys("ctrl-s");
    assert_eq!(app::theme::font_size(), 20.);
    // By mouse: a section, a plus button, and a click beside the dialog.
    t.keys("ctrl-,");
    t.click_at(733., 88.);
    let size = app::theme::font_size();
    t.click_at(799., 88.);
    assert_eq!((size, app::theme::font_size()), (19., 20.), "less, then more");
    t.click_at(120., 156.);
    assert_eq!(labels(&mut t).len(), 22);
    t.click_at(20., 480.);
    assert!(t.work(|w, _| w.preferences().is_none()));
    t.keys("ctrl-, escape");
    assert!(t.work(|w, _| w.preferences().is_none()));
    t.keys("ctrl-a x");
    assert_eq!(t.text(), "x", "the text has the focus again");
}

/// GPUI fails with letters of fonts that have signs in colors. They are not offered, and one in the settings is
/// replaced.
#[test]
fn fonts_with_signs_in_colors_are_left_out() {
    let mut t = Test::new("color-fonts", "a.txt", "one\n");
    let names = t.cx.update(|cx| cx.text_system().all_font_names());
    let shaping = t.cx.update(|cx| gpui::WindowTextSystem::new(cx.text_system().clone()));
    let Some(name) = names.iter().find(|name| app::theme::has_colored_letters(name, &shaping)) else {
        return println!("no such font is installed here");
    };
    let place = t.folder.join("settings.json");
    let settings = serde_json::json!({ "editor.fontFamily": name, "window.fontFamily": name });
    std::fs::write(&place, settings.to_string()).unwrap();
    t.change(|w, _, cx| w.use_settings(place, cx));
    t.screenshot();
}
