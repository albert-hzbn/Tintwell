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
