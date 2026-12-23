//! Drives the real window without a display: real key bindings, fonts and rendering.
//! With `SCREENSHOTS=folder`, saves what each test ends up showing.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use app::{commands::Entry, file::FileOnDisk, workspace::Workspace};
use gpui::{
    AnyWindowHandle, Entity, HeadlessAppContext, KeyContext, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, ScrollDelta, ScrollEvent, point, px, size,
};

/// The height of the menu bar and the tabs.
const TOP: f32 = 68.;

struct Test {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    workspace: Entity<Workspace>,
    folder: PathBuf,
    name: &'static str,
}

impl Test {
    fn new(name: &'static str, file: &str, content: &str) -> Test {
        let folder = std::env::temp_dir().join(format!("tintwell-window-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(file);
        std::fs::write(&path, content).unwrap();
        let opened = FileOnDisk::open(&path).unwrap();
        let root = folder.clone();

        let fonts = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new(app::theme::FONT));
        let mut cx =
            HeadlessAppContext::with_platform(fonts, Arc::new(()), gpui_platform::current_headless_renderer);
        cx.update(app::bind_keys);
        let window = cx
            .open_window(size(px(900.), px(500.)), |window, cx| {
                use gpui::AppContext;
                cx.new(|cx| Workspace::new(Some(opened), root, window, cx))
            })
            .unwrap();
        let workspace = cx.update(|cx| window.entity(cx).unwrap());
        let mut test = Test { cx, window: window.into(), workspace, folder, name };
        test.draw();
        test
    }

    fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
    }

    fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            let key = Keystroke::parse(key).unwrap();
            self.cx.update_window(self.window, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
            self.draw();
        }
    }

    fn event(&mut self, event: impl Into<PlatformInput>) {
        let event = event.into();
        let _ = self.cx.update_window(self.window, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
        self.draw();
    }

    fn click(&mut self, x: f32, y: f32, click_count: usize, modifiers: Modifiers) {
        let position = point(px(x), px(y));
        let button = MouseButton::Left;
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        }));
        self.event(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
    }

    /// Clicks the first button in the picture, found by its color.
    fn click_button(&mut self) {
        let image = self.screenshot();
        let color = app::theme::button();
        let channel = |v: f32| (v * 255.).round() as i32;
        let wanted = [channel(color.r), channel(color.g), channel(color.b)];
        let matches = |p: &image::Rgba<u8>| wanted.iter().zip(p.0).all(|(w, p)| (w - p as i32).abs() <= 2);
        let (x, y, _) = image.enumerate_pixels().find(|(_, _, p)| matches(p)).expect("a button");
        let scale = image.width() as f32 / 900.;
        self.click(x as f32 / scale + 4., y as f32 / scale + 4., 1, Modifiers::default());
    }

    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Test) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
            // Timers in tests do not follow the real clock.
            self.cx.advance_clock(Duration::from_millis(20));
            self.draw();
        }
    }

    fn notices(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).notices().map(str::to_owned).collect())
    }

    fn text(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).editor().read(cx).editor().buffer().text())
    }

    fn selected(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| {
            let editor = workspace.read(cx).editor().read(cx).editor();
            editor.buffer().text()[editor.newest().range()].to_owned()
        })
    }

    fn menu(&mut self) -> Option<(&'static str, Option<&'static str>)> {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).open_menu())
    }

    fn titles(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).titles())
    }

    /// What the open list shows.
    fn offered(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| {
            let picker = workspace.read(cx).picker().expect("a list is open");
            picker.read(cx).labels().map(str::to_owned).collect()
        })
    }

    fn position(&mut self) -> (u32, u32) {
        let workspace = self.workspace.clone();
        let position = self.cx.update(|cx| workspace.read(cx).editor().read(cx).editor().position());
        (position.line as u32, position.column as u32)
    }

    fn first_line(&mut self) -> usize {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).editor().read(cx).first_visible_line())
    }

    fn on_disk(&self, file: &str) -> String {
        std::fs::read_to_string(self.folder.join(file)).unwrap()
    }

    fn screenshot(&mut self) -> image::RgbaImage {
        self.draw();
        let image = self.cx.capture_screenshot(self.window).unwrap();
        if let Some(folder) = std::env::var_os("SCREENSHOTS") {
            image.save(PathBuf::from(folder).join(format!("{}.png", self.name))).unwrap();
        }
        image
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn typing_undo_and_saving() {
    let mut t = Test::new("typing", "a.txt", "one\ntwo\n");
    t.keys("end x shift-y enter z");
    assert_eq!(t.text(), "oneXy\nz\ntwo\n".replace("Xy", "xY"));
    t.keys("ctrl-s");
    assert_eq!(t.on_disk("a.txt"), "onexY\nz\ntwo\n");
    t.keys("ctrl-z ctrl-z ctrl-z");
    assert_eq!(t.text(), "one\ntwo\n");
    t.keys("ctrl-shift-z");
    assert_eq!(t.text(), "onexY\ntwo\n");
}

#[test]
fn clipboard_and_several_cursors() {
    let mut t = Test::new("cursors", "a.txt", "foo bar\nfoo baz\n");
    t.keys("ctrl-d ctrl-d q");
    assert_eq!(t.text(), "q bar\nq baz\n");
    t.keys("escape ctrl-a ctrl-c ctrl-end ctrl-v");
    assert_eq!(t.text(), "q bar\nq baz\nq bar\nq baz\n");
}

#[test]
fn the_mouse_finds_the_right_text() {
    let mut t = Test::new("mouse", "a.txt", "alpha beta\n\tgamma delta\n");
    // Line 2 is 20 to 40 pixels below the tabs. Far to the right means the end of the line.
    t.click(850., TOP + 30., 1, Modifiers::default());
    t.keys("!");
    assert_eq!(t.text(), "alpha beta\n\tgamma delta!\n");
    t.click(850., TOP + 10., 2, Modifiers::default());
    assert_eq!(t.selected(), "beta");
    t.click(850., TOP + 10., 3, Modifiers::default());
    assert_eq!(t.selected(), "alpha beta\n");
}

#[test]
fn the_view_follows_the_cursor_and_the_wheel() {
    let mut t = Test::new("scroll", "a.txt", &"line\n".repeat(1_000_000));
    t.keys("ctrl-end");
    let bottom = t.first_line();
    assert!(bottom > 999_900, "{bottom}");
    t.keys("up x");
    assert_eq!(t.first_line(), bottom, "the cursor was still visible");
    t.keys("ctrl-home");
    assert_eq!(t.first_line(), 0);
    t.event(PlatformInput::Scroll(ScrollEvent {
        position: point(px(400.), px(200.)),
        delta: ScrollDelta::Lines(point(0., -30.)),
        ..Default::default()
    }));
    assert_eq!(t.first_line(), 30);
}

#[test]
fn a_file_changed_by_another_program_is_not_overwritten() {
    let mut t = Test::new("conflict", "a.txt", "mine\n");
    t.keys("x");
    std::fs::write(t.folder.join("a.txt"), "changed elsewhere\n").unwrap();
    t.keys("ctrl-s");
    assert_eq!(t.on_disk("a.txt"), "changed elsewhere\n");
    let selected = t.selected();
    t.click_button();
    assert_eq!(t.on_disk("a.txt"), "xmine\n");
    assert_eq!(t.notices(), [""; 0]);
    assert_eq!(t.selected(), selected);
    t.keys("y");
    assert_eq!(t.text(), "xymine\n", "clicking the notice must not move the cursor");
}

/// Input methods first show text that is not final, and replace it as typing goes on.
#[test]
fn composing_with_an_input_method() {
    use gpui::EntityInputHandler;
    let mut t = Test::new("composing", "a.txt", "👋 \n");
    t.keys("end");
    let editor = t.cx.update(|cx| t.workspace.read(cx).editor().clone());
    let mut compose = |text: &str, done: bool| {
        t.cx.update_window(t.window, |_, window, cx| {
            editor.update(cx, |e, cx| {
                if done {
                    e.replace_text_in_range(None, text, window, cx);
                } else {
                    let end = text.encode_utf16().count();
                    e.replace_and_mark_text_in_range(None, text, Some(end..end), window, cx);
                }
                e.marked_text_range(window, cx)
            })
        })
        .unwrap()
    };
    assert_eq!(compose("に", false), Some(3..4));
    assert_eq!(compose("にほん", false), Some(3..6));
    assert_eq!(compose("日本", true), None);
    t.keys("!");
    assert_eq!(t.text(), "👋 日本!\n");
}

#[test]
fn problems_are_underlined() {
    use app::problem::{Diagnostic, Severity};
    let mut t = Test::new("problems", "demo.json", "{\n  \"count\": 12 13,\n}\n");
    let at = |column| text::Utf16Position { line: 1, column };
    let problem = Diagnostic {
        severity: Severity::Error,
        message: "Expected a comma".into(),
        start: at(14),
        end: at(16),
    };
    let workspace = t.workspace.clone();
    t.cx.update(|cx| {
        let editor = workspace.read(cx).editor().clone();
        editor.update(cx, |e, cx| e.set_diagnostics("test", &[problem], cx));
    });
    t.keys("f8");
    assert_eq!(t.position(), (1, 14));
    let image = t.screenshot();
    let red = image.pixels().filter(|p| p.0[0] > 200 && p.0[1] < 130 && p.0[2] < 130).count();
    assert!(red > 20, "no error underline was drawn");
}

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
fn the_question_before_closing() {
    let mut t = Test::new("closing", "main.rs", "fn main() {}\n");
    t.keys("x ctrl-n y ctrl-n z ctrl-q");
    t.screenshot();
    let asking = |t: &mut Test| {
        let workspace = t.workspace.clone();
        t.cx.update(|cx| workspace.read(cx).question().is_some())
    };
    assert!(asking(&mut t));
    // The files are listed above the buttons, in the middle of the window.
    t.click(330., 262., 1, Modifiers::default());
    assert!(!asking(&mut t), "clicking a file goes there");
    t.keys("!");
    assert_eq!(t.text(), "y!");
    t.keys("ctrl-q");
    t.click_button();
    assert!(!asking(&mut t), "a new file needs a place first");
    assert_eq!(t.on_disk("main.rs"), "xfn main() {}\n");
}

/// Not a pass or fail test of speed, since shared machines vary. Run with `--release --nocapture`.
#[test]
fn frame_times() {
    let line = "    let value = compute(input, 42); // a typical line of code\n";
    let mut t = Test::new("frames", "a.rs", &line.repeat(50_000));
    t.keys("ctrl-end up up");
    let mut measure = |name: &str, key: &'static str| {
        let key = Keystroke::parse(key).unwrap();
        let mut colored = vec![];
        let mut times: Vec<_> = (0..500)
            .map(|_| {
                let start = Instant::now();
                t.cx.update_window(t.window, |_, window, cx| {
                    window.dispatch_keystroke(key.clone(), cx);
                    window.draw(cx).clear(cx);
                })
                .unwrap();
                let frame = start.elapsed();
                // Colors follow from another thread.
                t.cx.run_until_parked();
                colored.push(start.elapsed());
                frame
            })
            .collect();
        times.sort();
        println!("{name:<10} p50 {:>8.2?}  p99 {:>8.2?}  max {:>8.2?}", times[250], times[495], times[499]);
        colored.sort();
        println!("{:<10} p50 {:>8.2?}  p99 {:>8.2?}", "  colored", colored[250], colored[495]);
    };
    measure("typing", "x");
    measure("new line", "enter");
    measure("page up", "pageup");
}

fn commands() -> impl Iterator<Item = (&'static str, &'static str, &'static str, Box<dyn gpui::Action>)> {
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

    t.click(52., 16., 1, Modifiers::default());
    assert_eq!(t.menu(), Some(("File", None)));
    t.event(PlatformInput::MouseMove(gpui::MouseMoveEvent {
        position: point(px(92.), px(16.)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    }));
    assert_eq!(t.menu().unwrap().0, "Edit");
    t.screenshot();
    // The first entry, Undo.
    t.click(120., 32. + 15., 1, Modifiers::default());
    assert_eq!((t.menu(), t.text().as_str()), (None, "b\na\n"));
    t.click(52., 16., 1, Modifiers::default());
    t.click(700., 300., 1, Modifiers::default());
    assert_eq!(t.menu(), None, "clicking elsewhere closes it");
}

#[test]
fn right_click_menu() {
    let mut t = Test::new("context-menu", "a.txt", "one two\n");
    let position = point(px(75.), px(TOP + 10.));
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
fn tabs_open_switch_and_close() {
    let mut t = Test::new("tabs", "a.txt", "a");
    t.keys("ctrl-n n e w");
    assert_eq!(t.titles(), ["a.txt", "Untitled-1 •"]);
    t.keys("ctrl-z");
    assert_eq!(t.titles(), ["a.txt", "Untitled-1"], "nothing is left to save");
    t.keys("ctrl-pagedown");
    assert_eq!(t.text(), "a");
    t.keys("ctrl-shift-tab ctrl-w");
    assert_eq!(t.titles(), ["a.txt"]);
    t.keys("ctrl-w");
    assert_eq!(t.titles(), ["Untitled-2"]);
    t.keys("ctrl-shift-t");
    assert_eq!(t.titles(), ["a.txt"], "a file replaces an unused tab");
    t.screenshot();
}

#[test]
fn finding_and_replacing() {
    let mut t = Test::new("find", "a.txt", "one two\none ONE\n");
    t.keys("ctrl-f o n e");
    let count = |t: &mut Test| {
        let workspace = t.workspace.clone();
        t.cx.update(|cx| workspace.read(cx).match_count())
    };
    assert_eq!((count(&mut t), t.selected().as_str()), (3, "one"));
    t.keys("alt-c");
    assert_eq!(count(&mut t), 2);
    t.keys("ctrl-h tab 1");
    t.screenshot();
    t.keys("ctrl-alt-enter");
    assert_eq!(t.text(), "1 two\n1 ONE\n");
    assert_eq!(count(&mut t), 0);
    t.keys("escape ctrl-z");
    assert_eq!(t.text(), "one two\none ONE\n");
    t.keys("ctrl-home f3 f3");
    assert_eq!(t.position(), (1, 3), "F3 works with the bar closed");
    t.keys("shift-f3 x");
    assert_eq!(t.text(), "x two\none ONE\n");
}

#[test]
fn replacing_one_at_a_time() {
    let mut t = Test::new("replace-one", "a.txt", "a a a\n");
    t.keys("ctrl-h a tab b enter enter");
    assert_eq!(t.text(), "b b a\n");
    t.keys("escape");
    assert_eq!(t.selected(), "a");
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

#[test]
fn zoom_and_view_settings() {
    let mut t = Test::new("view", "a.txt", &"text\n".repeat(50));
    t.keys("ctrl-= ctrl-= ctrl-= ctrl-= ctrl-= ctrl-k n ctrl-k b");
    t.screenshot();
    // Five steps make a line 32 pixels high, and without numbers text starts at the left.
    t.click(6., TOP + 40., 1, Modifiers::default());
    assert_eq!(t.position(), (1, 0));
    t.keys("ctrl-0");
    t.click(6., TOP + 50., 1, Modifiers::default());
    assert_eq!(t.position(), (2, 0));
}

impl Test {
    /// Uses a plain shell, whatever the account running the tests has.
    fn use_plain_shell(&mut self) {
        self.cx.allow_parking();
        let workspace = self.workspace.clone();
        let shell = ["/usr/bin/env", "PS1=$ ", "/bin/sh"].map(String::from).to_vec();
        self.cx.update(|cx| workspace.update(cx, |w, _| w.set_shell(Some(shell))));
    }

    fn screen(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).terminal().map_or(String::new(), |t| t.read(cx).screen_text()))
    }

    fn terminals(&mut self) -> usize {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).terminal_count())
    }
}

#[cfg(unix)]
#[test]
fn the_terminal_runs_programs() {
    let mut t = Test::new("terminal", "a.txt", "echo from-$((40+2))\nsecond\n");
    t.use_plain_shell();
    t.keys("ctrl-`");
    t.wait("the prompt", |t| t.screen().starts_with('$'));
    t.keys("p w d enter");
    let folder = t.folder.file_name().unwrap().to_str().unwrap().to_owned();
    t.wait("the folder", |t| t.screen().contains(&folder));

    // Ctrl+C belongs to the program here, and so do other keys that are shortcuts elsewhere.
    t.keys("s l e e p space 9 9 enter ctrl-c");
    t.wait("the interrupt", |t| t.screen().contains("^C"));
    t.keys("c a t enter ctrl-w ctrl-n ctrl-d ctrl-c");
    assert_eq!((t.titles().len(), t.terminals()), (1, 1));

    t.keys("ctrl-`");
    assert_eq!(t.screen(), "", "the panel is closed");
    t.keys("ctrl-home ctrl-k enter");
    t.wait("the line to run", |t| t.screen().contains("\nfrom-42"));
    t.keys("x");
    assert!(t.text().starts_with('x'), "the text kept the focus");

    let script = r"printf '\033[1;31mred\033[0m \033[7minverse\033[0m \033[38;5;42m世界👋\033[0m \033[4;3mline\033[0m|\n'";
    let terminal = t.cx.update(|cx| t.workspace.read(cx).terminal().unwrap().clone());
    t.cx.update(|cx| terminal.update(cx, |t, cx| t.run(script, cx)));
    t.wait("the colors", |t| t.screen().contains("line|"));
    t.screenshot();

    t.keys("ctrl-shift-`");
    assert_eq!(t.terminals(), 2);
    t.wait("the second prompt", |t| t.screen().starts_with('$'));
    t.keys("e x i t enter");
    t.wait("the shell to end", |t| t.terminals() == 1);
    t.keys("s t t y space s i z e enter");
    let (columns, lines) = t.cx.update(|cx| terminal.read(cx).grid_size());
    t.wait("the size", |t| t.screen().contains(&format!("\n{lines} {columns}")));
    t.keys("ctrl-shift-w");
    assert_eq!(t.terminals(), 0);
    t.keys("y");
    assert!(t.text().starts_with("xy"));
}

/// A program that prints as fast as it can must not block the window.
#[cfg(unix)]
#[test]
fn a_flood_of_output() {
    let mut t = Test::new("flood", "a.txt", "");
    t.use_plain_shell();
    t.keys("ctrl-`");
    t.wait("the prompt", |t| t.screen().starts_with('$'));
    let terminal = t.cx.update(|cx| t.workspace.read(cx).terminal().unwrap().clone());
    let start = Instant::now();
    t.cx.update(|cx| terminal.update(cx, |t, cx| t.run("seq 1 500000; echo fin", cx)));
    let mut slowest = Duration::ZERO;
    t.wait("the end", |t| {
        let frame = Instant::now();
        t.draw();
        slowest = slowest.max(frame.elapsed());
        t.screen().contains("\nfin")
    });
    println!("500,000 lines in {:.2?}, slowest frame {slowest:.2?}", start.elapsed());
    assert!(t.screen().contains("500000"));
}

/// A server on this computer that speaks the protocol of Ollama and LM Studio. It answers with
/// `replies` in turn and passes on what it was asked.
fn model_server(replies: &[&str]) -> (String, std::sync::mpsc::Receiver<serde_json::Value>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let mut replies = replies.iter().map(|r| r.to_string()).collect::<Vec<_>>().into_iter();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (mut request, mut buffer) = (String::new(), [0; 65536]);
            let body = loop {
                let n = stream.read(&mut buffer).unwrap();
                request += &String::from_utf8_lossy(&buffer[..n]);
                let Some((head, body)) = request.split_once("\r\n\r\n") else { continue };
                let head = head.to_lowercase();
                let length = head.lines().find_map(|l| l.strip_prefix("content-length: "));
                if body.len() >= length.map_or(0, |l| l.parse().unwrap()) {
                    break body.to_owned();
                }
            };
            let answer = if request.starts_with("GET") {
                r#"{"data":[{"id":"tiny"},{"id":"text-embed"}]}"#.to_owned()
            } else {
                sender.send(serde_json::from_str(&body).unwrap()).unwrap();
                let reply = replies.next().unwrap();
                if reply == "late" {
                    std::thread::sleep(Duration::from_millis(500));
                }
                let delta = serde_json::json!({ "choices": [{ "delta": { "content": reply } }] });
                format!("data: {delta}\n\ndata: [DONE]\n\n")
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
        }
    });
    (url, receiver)
}

impl Test {
    /// Offers only this server's model, chosen already if wanted.
    fn use_model(&mut self, url: &str, chosen: bool) {
        self.cx.allow_parking();
        let path = self.folder.join("ai.json");
        let mut settings = serde_json::json!({ "providers": [{ "name": "Test", "url": url }] });
        if chosen {
            settings["model"] = serde_json::json!({ "provider": "Test", "name": "tiny" });
        }
        std::fs::write(&path, settings.to_string()).unwrap();
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.update(cx, |w, _| w.use_ai_settings(path)));
    }

    fn answers(&mut self) -> Vec<(String, Option<String>)> {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).answers())
    }

    fn reviewing(&mut self) -> bool {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).is_reviewing())
    }
}

#[test]
fn asking_a_model() {
    let reply = "It adds:\n```rust\nlet x = 1;\n```\nThat is all.";
    let (url, asked) = model_server(&[reply, "Yes."]);
    let mut t = Test::new("assistant", "a.rs", "fn a() {}\nfn b() {}\n");
    t.use_model(&url, false);
    t.keys("ctrl-alt-i w h y enter");
    assert!(asked.try_recv().is_err(), "nothing is sent before a model is chosen");
    t.wait("the models", |t| t.offered().first().is_some_and(|m| m == "tiny"));
    assert!(!t.offered().iter().any(|m| m == "text-embed"));
    t.keys("enter");
    let settings: serde_json::Value = serde_json::from_str(&t.on_disk("ai.json")).unwrap();
    assert_eq!(settings["model"], serde_json::json!({ "provider": "Test", "name": "tiny" }));
    assert_eq!(settings["providers"][0]["name"], "Test", "other settings are kept");

    t.keys("enter");
    t.wait("the answer", |t| t.answers().first().is_some_and(|a| a.0 == reply && a.1.is_none()));
    let request = asked.recv().unwrap();
    assert_eq!(request["model"], "tiny");
    let sent = request["messages"][1]["content"].as_str().unwrap();
    assert!(sent.contains("From a.rs:") && sent.contains("fn b() {}") && sent.ends_with("why"), "{sent}");
    t.screenshot();

    t.keys("s u r e enter");
    t.wait("the second answer", |t| t.answers().get(1).is_some_and(|a| a.0 == "Yes."));
    assert_eq!(asked.recv().unwrap()["messages"].as_array().unwrap().len(), 4, "it remembers");
    t.keys("escape z");
    assert!(t.text().starts_with('z'), "Escape goes back to the text");
}

#[test]
fn editing_with_a_model() {
    let (url, asked) =
        model_server(&["```rust\nfn better() {}\n```", "fn worse() {}", "late", "fn last() {}"]);
    let mut t = Test::new("ai-edit", "a.rs", "fn a() {}\nfn b() {}\n");
    t.use_model(&url, true);
    t.keys("ctrl-i r e n a m e enter");
    t.wait("the edit", |t| t.reviewing());
    assert_eq!(t.text(), "fn better() {}\nfn b() {}\n");
    assert_eq!(t.selected(), "fn better() {}");
    let prompt = asked.recv().unwrap()["messages"][1]["content"].as_str().unwrap().to_owned();
    assert!(
        prompt.contains("The part to change:\n```\nfn a() {}\n```") && prompt.contains("change it: rename"),
        "{prompt}"
    );
    t.screenshot();
    // Work elsewhere does not get in the way of undoing the edit.
    t.keys("ctrl-end x ctrl-alt-z");
    assert_eq!(t.text(), "fn a() {}\nfn b() {}\nx");
    assert!(!t.reviewing());

    t.keys("ctrl-home ctrl-i y enter");
    t.wait("the second edit", |t| t.reviewing());
    t.keys("ctrl-alt-y ctrl-alt-z");
    assert_eq!(t.text(), "fn worse() {}\nfn b() {}\nx", "it was kept");

    // The user is faster than the model.
    t.keys("ctrl-home ctrl-i n enter right q");
    t.wait("the refusal", |t| t.notices().iter().any(|n| n.contains("in the meantime")));
    assert_eq!(t.text(), "fqn worse() {}\nfn b() {}\nx");

    // Undoing asks first when the user has worked on the text that the model wrote.
    t.keys("ctrl-home ctrl-i m enter");
    t.wait("the last edit", |t| t.reviewing());
    t.keys("left right right z ctrl-alt-z");
    assert_eq!(t.text().lines().next(), Some("fnz last() {}"));
    assert!(t.notices().iter().any(|n| n.contains("after the model did")));
}

/// With LM Studio running: `REAL_MODEL=name cargo test -p app --test window -- --ignored`.
#[test]
#[ignore = "needs a model server"]
fn a_real_local_model() {
    let mut t = Test::new("real-model", "a.py", "def add(a, b):\n    return a - b\n");
    let model = std::env::var("REAL_MODEL").expect("the name of a model");
    t.use_model("http://localhost:1/v1", false);
    let settings = serde_json::json!({ "model": { "provider": "LM Studio", "name": model } });
    std::fs::write(t.folder.join("ai.json"), settings.to_string()).unwrap();
    let start = Instant::now();
    let patient = |t: &mut Test, done: fn(&mut Test) -> bool| {
        while !done(t) {
            assert!(start.elapsed() < Duration::from_secs(240), "no answer: {:?}", t.notices());
            std::thread::sleep(Duration::from_millis(50));
            t.draw();
        }
    };
    t.keys("ctrl-alt-i w h a t space i s space w r o n g ? enter");
    patient(&mut t, |t| !t.answers()[0].0.is_empty() || t.answers()[0].1.is_some());
    println!("first words after {:.1?}", start.elapsed());
    patient(&mut t, |t| {
        let workspace = t.workspace.clone();
        !t.cx.update(|cx| workspace.read(cx).is_answering())
    });
    println!("answer after {:.1?}: {:?}", start.elapsed(), t.answers());
    assert_eq!(t.answers()[0].1, None);
    t.keys("escape down ctrl-i r e t u r n space a space + space b enter");
    patient(&mut t, |t| t.reviewing() || !t.notices().is_empty());
    println!("edit after {:.1?}: {:?} {:?}", start.elapsed(), t.text(), t.notices());
    t.screenshot();
    assert_eq!(t.text(), "def add(a, b):\n    return a + b\n");
    t.keys("ctrl-alt-z");
    assert_eq!(t.text(), "def add(a, b):\n    return a - b\n");
}

#[cfg(unix)]
#[test]
fn working_on_another_computer() {
    let mut t = Test::new("ssh", "local.txt", "local\n");
    t.use_plain_shell();
    let host = t.folder.canonicalize().unwrap().join("host");
    std::fs::create_dir_all(host.join("src")).unwrap();
    std::fs::write(host.join("src/main.rs"), "fn main() {}\n").unwrap();
    let config = t.folder.join("ssh-config");
    let login = t.folder.join("logged-in");
    std::fs::write(&config, format!("Host locked:{} other *.example\n", login.display())).unwrap();
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    let workspace = t.workspace.clone();
    t.cx.update(|cx| workspace.update(cx, |w, _| w.use_ssh(program, config)));

    // This host wants a password, which only ssh itself gets to see.
    t.keys("ctrl-alt-o");
    assert_eq!(t.offered().len(), 2);
    t.keys("l o c k e d enter");
    t.wait("the question", |t| t.screen().contains("password:"));
    t.keys("s e c r e t enter");
    t.wait("the captcha", |t| t.screen().contains("K7Q:"));
    t.type_text("K7Q");
    t.keys("enter");
    t.wait("the second factor", |t| t.screen().contains("One-time code:"));
    t.type_text("123456");
    t.screenshot();
    t.keys("enter");
    t.wait("the home folder", |t| t.browsing());
    let path = host.to_str().unwrap().to_owned();
    t.type_text(&path);
    t.keys("enter");
    t.wait("the folder", |t| t.browsing() && t.offered().iter().any(|n| n == "src/"));
    assert_eq!(t.offered(), ["Open this folder", "../", "src/"]);
    t.keys("enter");
    t.wait("its files", |t| t.tree() == ["src"]);
    t.keys("down right");
    t.wait("the files inside", |t| t.tree() == ["src", "  main.rs"]);
    t.keys("ctrl-p");
    t.wait("all files", |t| t.browsing() && t.offered() == ["src/main.rs"]);
    t.keys("escape down enter");
    t.wait("the file", |t| t.text() == "fn main() {}\n");

    t.keys("x ctrl-s y");
    t.wait("the save", |t| t.on_disk("host/src/main.rs") == "xfn main() {}\n");
    assert!(t.titles().iter().any(|n| n == "main.rs •"), "what was typed since is not saved");
    t.keys("ctrl-s");
    t.wait("the second save", |t| t.titles().iter().any(|n| n == "main.rs"));
    assert_eq!(t.on_disk("host/src/main.rs"), "xyfn main() {}\n");

    // Opening it again goes to its tab, whatever is on the host.
    t.keys("ctrl-n ctrl-shift-e enter");
    assert_eq!(t.text(), "xyfn main() {}\n", "at once");
    std::fs::write(host.join("src/main.rs"), "theirs\n").unwrap();
    t.keys("z ctrl-s");
    t.wait("the warning", |t| t.notices().iter().any(|n| n.contains("another program")));
    assert_eq!(t.on_disk("host/src/main.rs"), "theirs\n");

    // New texts and terminals belong to the host too.
    t.keys("ctrl-n n e w ctrl-s");
    t.type_text("new.txt");
    t.keys("enter");
    t.wait("the new file", |t| host.join("new.txt").exists() && t.titles().iter().any(|n| n == "new.txt"));
    assert_eq!(t.on_disk("host/new.txt"), "new");
    t.wait("the new file in the tree", |t| t.tree() == ["src", "  main.rs", "new.txt"]);
    t.screenshot();
    t.keys("ctrl-shift-`");
    t.wait("the remote shell", |t| t.screen().contains("Welcome to locked"));
    t.type_text("pwd");
    t.keys("enter");
    t.wait("the remote folder", |t| t.screen().contains(&path));

    t.keys("ctrl-alt-d");
    let workspace = t.workspace.clone();
    assert!(t.cx.update(|cx| workspace.read(cx).remote_host().is_none()));
    t.wait("this computer's files", |t| t.tree().iter().any(|n| n == "local.txt"));
    t.keys("ctrl-alt-o");
    t.type_text("unknown");
    t.keys("enter");
    t.wait("the failure", |t| t.notices().iter().any(|n| n.contains("Could not resolve")));
}

#[cfg(unix)]
#[test]
fn saved_hosts() {
    let mut t = Test::new("hosts", "a.txt", "");
    let host = t.folder.canonicalize().unwrap().join("host");
    std::fs::create_dir_all(&host).unwrap();
    std::fs::write(host.join("page.html"), "").unwrap();
    let file = t.folder.join("ssh.json");
    let ssh = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    let (workspace, saved) = (t.workspace.clone(), file.clone());
    t.cx.update(|cx| {
        workspace.update(cx, |w, _| {
            w.use_ssh(ssh, "/dev/null".into());
            w.use_hosts(saved, env!("CARGO_BIN_EXE_tintwell").into());
        })
    });

    // The menu opens the file, with an example to change.
    t.keys("ctrl-alt-h");
    assert!(t.text().contains("\"name\": \"Example\""), "{}", t.text());
    let login = t.folder.join("logged-in");
    let content = serde_json::json!({ "hosts": [{
        "name": "My server", "host": format!("vault:{}", login.display()), "user": "me",
        "folder": host, "password": "pass word",
    }] });
    std::fs::write(&file, content.to_string()).unwrap();
    t.keys("ctrl-k u ctrl-alt-o");
    assert_eq!(t.offered(), ["My server", "Add a host…", "Edit all hosts"]);
    t.screenshot();
    // No question is asked, and the saved folder opens.
    t.keys("enter");
    t.wait("the host's folder", |t| t.tree() == ["page.html"]);
    assert_eq!(t.notices(), [""; 0]);
    assert!(login.exists());
    t.keys("ctrl-alt-d");

    // Another host can be saved after connecting to it.
    t.keys("ctrl-alt-o");
    t.type_text("me@box");
    t.keys("enter");
    t.wait("the offer", |t| t.notices().iter().any(|n| n == "Save me@box for the next time?"));
    t.keys("escape");
    t.click_button();
    t.keys("ctrl-alt-o");
    assert_eq!(t.offered(), ["My server", "me@box", "Add a host…", "Edit all hosts"]);
    t.keys("escape");

    // A wrong password leads to the usual question instead of trying again.
    std::fs::remove_file(&login).unwrap();
    std::fs::write(&file, content.to_string().replace("pass word", "wrong")).unwrap();
    t.keys("ctrl-alt-d ctrl-alt-o enter");
    t.wait("the terminal", |t| t.notices().iter().any(|n| n.contains("Answer in the terminal")));
    // A mistake in the file is explained.
    std::fs::write(&file, "{ \"hosts\": [ }").unwrap();
    t.keys("ctrl-alt-o");
    assert!(t.notices().iter().any(|n| n.contains("line 1 column 14")), "{:?}", t.notices());
}

#[cfg(unix)]
#[test]
fn all_hosts_are_in_one_file() {
    let mut t = Test::new("one-file", "a.txt", "");
    let (file, config) = (t.folder.join("ssh.json"), t.folder.join("config"));
    let from_vs_code =
        "Host prod\n  HostName 10.0.0.5\n  User root\n  ProxyJump gate\nHost gate\n  Port 2200\n";
    std::fs::write(&config, from_vs_code).unwrap();
    let ssh = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    let (workspace, saved, used) = (t.workspace.clone(), file.clone(), config.clone());
    t.cx.update(|cx| {
        workspace.update(cx, |w, _| {
            w.use_ssh(ssh, used);
            w.use_hosts(saved, env!("CARGO_BIN_EXE_tintwell").into());
        })
    });
    let hosts = || -> serde_json::Value {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file).unwrap()).unwrap()["hosts"].take()
    };
    let line = |t: &mut Test| {
        let line = t.position().0 as usize;
        t.text().lines().nth(line).unwrap().trim().to_owned()
    };

    // Those from the ssh configuration are in the file as soon as they are in the list.
    t.keys("ctrl-alt-o");
    assert_eq!(t.offered(), ["prod", "gate", "Add a host…", "Edit all hosts"]);
    let prod = serde_json::json!({ "name": "prod", "host": "10.0.0.5", "user": "root", "proxyJump": "gate" });
    let gate = serde_json::json!({ "name": "gate", "host": "gate", "port": 2200 });
    assert_eq!(hosts(), serde_json::json!([prod, gate]));
    t.screenshot();
    // Edit goes to the host in the file, and what is changed there counts.
    t.keys("down ctrl-e");
    assert_eq!(line(&mut t), "\"name\": \"gate\",");
    t.keys("end shift-home");
    t.type_text("\"name\": \"door\",");
    // Nothing is added to a file with unsaved changes.
    t.keys("ctrl-alt-a");
    assert!(t.notices().iter().any(|n| n.contains("Save the changes")), "{:?}", t.notices());
    assert_eq!(hosts().as_array().unwrap().len(), 2);
    t.keys("ctrl-s ctrl-alt-o");
    assert_eq!(t.offered(), ["prod", "door", "Add a host…", "Edit all hosts"], "gate does not come back");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), from_vs_code);

    // A new one is added to the same file, and the tab that is open already goes there.
    t.keys("up up enter");
    assert_eq!(line(&mut t), "\"name\": \"New host\",");
    assert_eq!(hosts()[2]["name"], "New host");
    t.keys("ctrl-alt-h");
    assert_eq!(t.titles(), ["a.txt", "ssh.json"]);
}

#[cfg(unix)]
#[test]
fn a_login_that_ends_says_why() {
    let mut t = Test::new("ssh-ends", "a.txt", "");
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    let workspace = t.workspace.clone();
    t.cx.update(|cx| workspace.update(cx, |w, _| w.use_ssh(program, "/dev/null".into())));
    t.keys("ctrl-alt-o");
    t.type_text("locked:/no/such/file");
    t.keys("enter");
    t.wait("the question", |t| t.screen().contains("password:"));
    t.type_text("wrong");
    t.keys("enter");
    t.wait("the reason", |t| t.notices().iter().any(|n| n.contains("The login ended")));
    assert!(!t.notices().iter().any(|n| n.contains("wrong")), "what was typed is not repeated");
}

#[test]
fn opening_a_folder() {
    let mut t = Test::new("folder", "notes.txt", "notes\n");
    let project = t.folder.join("project");
    std::fs::create_dir_all(project.join("src/deep")).unwrap();
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::write(project.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(project.join("README.md"), "# Read me\n").unwrap();
    let (window, workspace) = (t.window, t.workspace.clone());
    t.cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |w, cx| w.open_folder(&project, window, cx));
    })
    .unwrap();
    t.wait("the files", |t| t.tree() == ["src", "README.md"]);
    t.keys("down enter");
    t.wait("the files inside", |t| t.tree() == ["src", "  deep", "  main.rs", "README.md"]);
    t.keys("down down enter");
    assert_eq!(t.text(), "fn main() {}\n");
    assert_eq!(t.titles(), ["notes.txt", "main.rs"], "open files stay");
    t.screenshot();
    // The focus is in the text now, and the shortcut goes back to the tree and then closes it.
    t.keys("x ctrl-shift-e left left");
    t.wait("only the top", |t| t.tree() == ["src", "README.md"]);
    assert_eq!(t.text(), "xfn main() {}\n");
    // The second line, below the tabs' height and the first.
    t.click(60., TOP + 33., 1, Modifiers::default());
    assert_eq!(t.text(), "# Read me\n");
    // Hidden files can be hidden, by keyboard and with the button at the top.
    std::fs::write(project.join(".env"), "").unwrap();
    std::fs::create_dir_all(project.join(".config")).unwrap();
    t.click(216., TOP - 18., 1, Modifiers::default());
    t.wait("the new ones", |t| t.tree() == [".config", "src", ".env", "README.md"]);
    t.screenshot();
    t.keys("ctrl-k h");
    assert_eq!(t.tree(), ["src", "README.md"]);
    t.screenshot();
    t.click(194., TOP - 18., 1, Modifiers::default());
    assert_eq!(t.tree(), [".config", "src", ".env", "README.md"]);
    // The click has moved the focus there.
    t.keys("ctrl-shift-e");
    assert!(t.tree().is_empty());
    t.keys("ctrl-p");
    t.wait("its files in the list", |t| t.browsing() && t.offered().iter().any(|n| n == "src/main.rs"));
    assert!(!t.offered().iter().any(|n| n.contains("notes")));
}

#[test]
fn choosing_a_theme() {
    let code =
        "// Greets.\nfn main() {\n    let name = \"world\";\n    println!(\"hello, {name}\", 42);\n}\n";
    let mut t = Test::new("theme", "main.rs", code);
    let settings = t.folder.join("settings.json");
    std::fs::write(&settings, r#"{ "other": 1 }"#).unwrap();
    let workspace = t.workspace.clone();
    t.cx.update(|cx| workspace.update(cx, |w, cx| w.use_settings(settings.clone(), cx)));
    let background = |t: &mut Test| {
        let image = t.screenshot();
        let [r, g, b, _] = image.get_pixel(image.width() - 40, image.height() - 80).0;
        (r as u32) << 16 | (g as u32) << 8 | b as u32
    };
    let own = background(&mut t);
    t.keys("ctrl-k ctrl-t");
    assert_eq!(t.offered().len(), 20);
    t.type_text("solarized light");
    assert_eq!(background(&mut t), 0xfdf6e3, "the selected one shows at once");
    t.keys("escape");
    assert_eq!(background(&mut t), own, "it was only tried out");
    t.keys("ctrl-k ctrl-t");
    t.type_text("quiet");
    t.click(20., 480., 1, Modifiers::default());
    assert_eq!(background(&mut t), own, "a click elsewhere cancels too");
    t.keys("ctrl-k ctrl-t");
    t.type_text("light modern");
    t.keys("enter");
    assert_eq!(background(&mut t), 0xffffff);
    let saved: serde_json::Value = serde_json::from_str(&t.on_disk("settings.json")).unwrap();
    assert_eq!(saved, serde_json::json!({ "other": 1, "workbench.colorTheme": "Light Modern" }));
    // The next start, on another thread as in another process.
    app::theme::set_current(app::theme::find("Monokai").unwrap());
    let workspace = t.workspace.clone();
    t.cx.update(|cx| workspace.update(cx, |w, cx| w.use_settings(settings, cx)));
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
        t.name = theme.id;
        t.screenshot();
    }
}

#[test]
fn window_buttons() {
    let mut t = Test::new("buttons", "a.txt", "");
    let workspace = t.workspace.clone();
    t.cx.update(|cx| workspace.update(cx, |w, _| w.always_draw_frame()));
    t.keys("x");
    t.screenshot();
    // The close button asks about unsaved changes, so the window stays for now.
    t.click(880., 13., 1, Modifiers::default());
    assert_eq!(t.text(), "x");
}

impl Test {
    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let key = Keystroke { key: c.to_string(), key_char: Some(c.to_string()), ..Default::default() };
            self.cx.update_window(self.window, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
        }
        self.draw();
    }

    /// What the file tree shows, if it is open.
    fn tree(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).file_tree().map_or(vec![], |t| t.read(cx).lines()))
    }

    /// Whether a list is open and filled.
    fn browsing(&mut self) -> bool {
        let workspace = self.workspace.clone();
        self.cx.update(|cx| workspace.read(cx).picker().is_some_and(|p| p.read(cx).labels().next().is_some()))
    }
}

/// With a server whose key ssh does not know yet: `SSH_PROGRAM=path SSH_HOST=name cargo test ...`.
/// `SSH_PROGRAM` may be a script that adds options such as `-F`.
#[cfg(unix)]
#[test]
#[ignore = "needs an SSH server"]
fn a_real_ssh_server() {
    let mut t = Test::new("real-ssh", "a.txt", "");
    t.use_plain_shell();
    let host = t.folder.canonicalize().unwrap().join("host");
    std::fs::create_dir_all(&host).unwrap();
    // Large, to go through ssh's buffers many times.
    let content = "Grüße 👋 \\ ' \" $HOME\n".repeat(200_000);
    std::fs::write(host.join("big file.txt"), &content).unwrap();
    let program = PathBuf::from(std::env::var("SSH_PROGRAM").unwrap());
    let workspace = t.workspace.clone();
    t.cx.update(|cx| workspace.update(cx, |w, _| w.use_ssh(program, "/dev/null".into())));
    t.keys("ctrl-alt-o");
    t.type_text(&std::env::var("SSH_HOST").unwrap());
    t.keys("enter");
    t.wait("the question about the new host", |t| t.screen().contains("(yes/no"));
    t.type_text("yes");
    t.keys("enter");
    t.wait("the home folder", |t| t.browsing());
    t.type_text(host.to_str().unwrap());
    t.keys("enter");
    t.wait("the folder", |t| t.browsing() && t.offered().iter().any(|n| n == "big file.txt"));
    t.type_text("big");
    let start = Instant::now();
    t.keys("enter");
    t.wait("the file", |t| t.text().len() == content.len());
    println!("opened {} MB in {:.2?}", content.len() >> 20, start.elapsed());
    assert!(t.text() == content);
    t.screenshot();
    let start = Instant::now();
    t.keys("x ctrl-s");
    t.wait("the save", |t| !t.titles().iter().any(|n| n.contains('•')));
    println!("saved in {:.2?}", start.elapsed());
    assert!(t.on_disk("host/big file.txt") == format!("x{content}"));
    t.keys("ctrl-shift-`");
    t.type_text("echo $SSH_CONNECTION");
    t.keys("enter");
    t.wait("the remote shell", |t| t.screen().contains("127.0.0.1 "));
    t.keys("ctrl-alt-d");
    t.wait("the remote shells to end", |t| t.terminals() == 0);
}

/// With a file of saved hosts, connects to the first one without any question:
/// `SSH_PROGRAM=path SSH_HOSTS=file cargo test ...`.
#[cfg(unix)]
#[test]
#[ignore = "needs an SSH server with a password"]
fn a_real_saved_password() {
    let mut t = Test::new("real-password", "a.txt", "");
    let program = PathBuf::from(std::env::var("SSH_PROGRAM").unwrap());
    let hosts = PathBuf::from(std::env::var("SSH_HOSTS").unwrap());
    let workspace = t.workspace.clone();
    t.cx.update(|cx| {
        workspace.update(cx, |w, _| {
            w.use_ssh(program, "/dev/null".into());
            w.use_hosts(hosts, env!("CARGO_BIN_EXE_tintwell").into());
        })
    });
    t.keys("ctrl-alt-o enter");
    t.wait("an answer", |t| t.browsing() || !t.notices().is_empty());
    assert_eq!(t.notices(), [""; 0]);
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
    assert_eq!(fonts[..3], ["Text size", "Interface size", "Standard font and sizes"]);
    assert!(fonts.iter().any(|name| name == app::theme::FONT), "{fonts:?}");
    let before = t.screenshot();
    t.keys("right right left down right right");
    assert_eq!((app::theme::font_size(), app::theme::window_font_size()), (17., 16.));
    assert_eq!((saved(&t, "editor.fontSize"), saved(&t, "window.fontSize")), (17.0.into(), 16.0.into()));
    assert_eq!(saved(&t, "other"), 1);
    assert_ne!(t.screenshot(), before);
    t.keys("down enter");
    assert_eq!((app::theme::font_size(), app::theme::window_font_size()), (15., 14.));

    // Themes.
    t.keys("tab");
    assert_eq!(labels(&mut t).len(), 20);
    t.keys("down enter");
    assert_eq!(saved(&t, "workbench.colorTheme"), app::theme::current().id);

    // Line numbers, the status bar and tabs.
    t.keys("tab space down left down left left");
    assert_eq!(saved(&t, "editor.lineNumbers"), "off");
    assert_eq!(saved(&t, "workbench.statusBar.visible"), false);
    assert_eq!(saved(&t, "editor.tabSize"), 2);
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
    t.keys("ctrl-a");
    t.type_text(r#"{ "editor.fontSize": 20 }"#);
    t.keys("ctrl-s");
    assert_eq!(app::theme::font_size(), 20.);
    // By mouse: a section, a plus button, and a click beside the dialog.
    t.keys("ctrl-,");
    t.click(733., 88., 1, Modifiers::default());
    let size = app::theme::font_size();
    t.click(799., 88., 1, Modifiers::default());
    assert_eq!((size, app::theme::font_size()), (19., 20.), "less, then more");
    t.click(120., 122., 1, Modifiers::default());
    assert_eq!(labels(&mut t).len(), 20);
    t.click(20., 480., 1, Modifiers::default());
    let workspace = t.workspace.clone();
    assert!(t.cx.update(|cx| workspace.read(cx).preferences().is_none()));
    t.keys("ctrl-, escape");
    let workspace = t.workspace.clone();
    assert!(t.cx.update(|cx| workspace.read(cx).preferences().is_none()));
    t.keys("ctrl-a x");
    assert_eq!(t.text(), "x", "the text has the focus again");
}

#[test]
fn several_files_at_once() {
    let mut t = Test::new("split", "a.txt", "a\n");
    let folder = t.folder.clone();
    for name in ["b.txt", "c.txt"] {
        std::fs::write(folder.join(name), name).unwrap();
        let (window, workspace, path) = (t.window, t.workspace.clone(), folder.join(name));
        t.cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |w, cx| w.open_path(&path, window, cx))
        })
        .unwrap();
    }
    t.draw();
    let panes = |t: &mut Test| {
        let workspace = t.workspace.clone();
        t.cx.update(|cx| workspace.read(cx).panes())
    };
    let drag = |t: &mut Test, from: (f32, f32), to: (f32, f32)| {
        let at = |(x, y): (f32, f32)| point(px(x), px(y));
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        t.event(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: at(from),
            modifiers,
            click_count: 1,
            first_mouse: false,
        }));
        let steps = [(from.0 + 8., from.1), ((from.0 + to.0) / 2., (from.1 + to.1) / 2.), to, to];
        for step in steps {
            t.event(PlatformInput::MouseMove(MouseMoveEvent {
                position: at(step),
                pressed_button: Some(button),
                modifiers,
            }));
        }
        if t.name == "split" && to.0 > 800. {
            t.screenshot();
        }
        t.event(PlatformInput::MouseUp(MouseUpEvent { button, position: at(to), modifiers, click_count: 1 }));
        t.draw();
    };
    assert_eq!(panes(&mut t), ["c.txt"]);
    let row = TOP - 18.;
    // The first tab to the right edge, and the second one to the bottom of that.
    drag(&mut t, (40., row), (880., 250.));
    assert_eq!(panes(&mut t), ["c.txt", "a.txt"]);
    assert_eq!(t.text(), "a\n", "it is the active one");
    drag(&mut t, (150., row), (700., 460.));
    assert_eq!(panes(&mut t), ["c.txt", "a.txt", "b.txt"]);
    t.screenshot();
    // A click makes a pane the active one, and what is typed goes there.
    t.click(200., 200., 1, Modifiers::default());
    t.keys("ctrl-end x");
    assert_eq!(t.text(), "c.txtx");
    t.keys("f6 ctrl-end y");
    assert_eq!(t.text(), "a\ny");
    t.keys("ctrl-s");
    assert_eq!(t.on_disk("a.txt"), "a\ny");
    // The line between them moves.
    let before = t.screenshot();
    drag(&mut t, (450., 300.), (300., 300.));
    assert_ne!(t.screenshot(), before);
    assert_eq!(panes(&mut t).len(), 3);
    // Closing a tab gives its space to the neighbor, and closing a split keeps the tab.
    t.keys("ctrl-w");
    assert_eq!(panes(&mut t), ["c.txt", "b.txt"]);
    t.keys("ctrl-k x");
    assert_eq!((panes(&mut t).len(), t.titles().len()), (1, 2));
    // By keyboard: what is not on screen shows beside it, or a new file.
    t.keys("ctrl-\\");
    assert_eq!(panes(&mut t).len(), 2);
    t.keys("ctrl-k ctrl-\\");
    assert_eq!((panes(&mut t).len(), t.titles().len()), (3, 3));
    // Files come from the tree too.
    let (window, workspace) = (t.window, t.workspace.clone());
    t.cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |w, cx| w.open_folder(&folder, window, cx))
    })
    .unwrap();
    t.wait("the tree", |t| !t.tree().is_empty());
    t.draw();
    drag(&mut t, (60., 32. + 36. + 13.), (720., 75.));
    // It took the place of the unused new file, but where it was dropped.
    assert_eq!(panes(&mut t), ["b.txt", "a.txt", "c.txt"]);
    assert_eq!(t.text(), "a\ny");
}
