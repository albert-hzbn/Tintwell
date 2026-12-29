//! Shells in the terminal panel.

use std::time::{Duration, Instant};

use testing::Test;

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

/// Pastes and copies in the terminal that is open, in every way there is.
#[cfg(unix)]
fn copy_and_paste(t: &mut Test) {
    for (i, key) in ["ctrl-v", "ctrl-shift-v", "shift-insert"].into_iter().enumerate() {
        t.set_clipboard(&format!("echo pasted-$(({i}+70))"));
        t.keys(key);
        t.wait("the pasted text", |t| t.screen().contains(&format!("(({i}+70))")));
        t.keys("enter");
        t.wait("what it prints", |t| t.screen().contains(&format!("\npasted-7{i}")));
    }
    // The panel is at the bottom of the window.
    let (x, y) = (300., 400.);
    t.set_clipboard("echo by-$((40+2))-menu");
    t.choose(x, y, "Paste");
    t.keys("enter");
    t.wait("the menu's paste", |t| t.screen().contains("\nby-42-menu"));

    t.choose(x, y, "Select All");
    t.choose(x, y, "Copy");
    assert!(t.clipboard().contains("by-42-menu"), "{}", t.clipboard());
    // Ctrl+C copies what is selected, and then stops programs again.
    t.set_clipboard("something else");
    t.keys("ctrl-c");
    assert!(t.clipboard().contains("by-42-menu"));
    t.keys("s l e e p space 9 9 enter ctrl-c");
    t.wait("the interrupt", |t| t.screen().contains("^C"));
}

#[cfg(unix)]
#[test]
fn copying_and_pasting_in_the_terminal() {
    let mut t = Test::new("terminal-paste", "a.txt", "");
    t.use_plain_shell();
    t.keys("ctrl-`");
    t.wait("the prompt", |t| t.screen().starts_with('$'));
    copy_and_paste(&mut t);
    t.press(gpui::MouseButton::Right, 300., 400.);
    t.screenshot();
    t.keys("escape");
    // Without a text to paste, the program gets the key.
    t.cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem { entries: vec![] }));
    t.keys("c a t enter ctrl-v enter");
    t.wait("the key", |t| t.screen().contains("^M"));
}

#[cfg(unix)]
#[test]
fn copying_and_pasting_from_here_to_a_host() {
    let mut t = Test::new("remote-paste", "a.txt", "echo from-$((40+2))\n");
    let program = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh");
    t.change(|w, _, _| w.use_ssh(program, "/dev/null".into()));
    // Copied from a text on this computer, before connecting.
    t.keys("ctrl-c ctrl-alt-o");
    t.type_text("box");
    t.keys("enter");
    t.wait("the host's folder", |t| t.browsing());
    t.keys("enter ctrl-shift-`");
    t.wait("the remote shell", |t| t.screen().contains("Welcome to box"));
    t.keys("ctrl-v");
    t.wait("the line from here", |t| t.screen().contains("from-$((40+2))"));
    // The line break at its end does not run it if the shell knows about pasting.
    t.keys("enter");
    t.wait("what it prints", |t| t.screen().contains("\nfrom-42"));
    copy_and_paste(&mut t);
}

#[cfg(unix)]
#[test]
fn what_is_typed_after_a_large_paste_comes_after_it() {
    let mut t = Test::new("terminal-large", "a.txt", "");
    t.use_plain_shell();
    t.keys("ctrl-`");
    t.wait("the prompt", |t| t.screen().starts_with('$'));
    t.type_text("stty -echo; wc -c; echo then-$((40+2))");
    t.keys("enter");
    let much = "nothing in this line\n".repeat(60_000);
    t.set_clipboard(&much);
    // The paste is put together in the background, and the end of the file has to come after all of it.
    t.quick_keys("ctrl-v x enter ctrl-d");
    t.wait("the end", |t| t.screen().contains("\nthen-42"));
    assert!(t.screen().contains(&(much.len() + 2).to_string()), "{}", t.screen());
}

#[cfg(target_os = "linux")]
#[test]
fn the_middle_button_pastes_what_is_selected() {
    let mut t = Test::new("middle", "a.txt", "echo mid-$((40+2))\n");
    t.use_plain_shell();
    t.keys("ctrl-`");
    t.wait("the prompt", |t| t.screen().starts_with('$'));
    t.set_clipboard("something else");
    t.drag((60., testing::TEXT + 10.), (850., testing::TEXT + 10.), 1);
    t.press(gpui::MouseButton::Middle, 300., 400.);
    t.keys("enter");
    t.wait("the selected text", |t| t.screen().contains("\nmid-42"));
    assert_eq!(t.clipboard(), "something else");
}

#[cfg(unix)]
#[test]
fn closing_several_terminals() {
    let mut t = Test::new("terminals", "a.txt", "");
    t.use_plain_shell();
    t.keys("ctrl-shift-` ctrl-shift-` ctrl-shift-`");
    assert_eq!(t.terminals(), 3);
    t.keys("ctrl-alt-w");
    assert_eq!(t.terminals(), 1);
    t.keys("ctrl-shift-` ctrl-alt-x");
    assert_eq!(t.terminals(), 0);
}
