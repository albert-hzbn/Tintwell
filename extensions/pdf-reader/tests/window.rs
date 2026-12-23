//! Drives the editor's real window with the real extension, from adding it to removing it.
#![cfg(target_os = "linux")]

mod common;
#[path = "../../../tools/extensions/testing.rs"]
mod testing;

use std::{path::Path, time::Instant};

use app::viewer::Viewer;
use gpui::{PlatformInput, ScrollDelta, ScrollEvent, point, px};
use testing::*;

const EXTENSION: (&str, &str, &str) =
    ("pdf-reader", env!("CARGO_BIN_EXE_pdf-reader"), include_str!("../extension.json"));

fn is_red(p: [u8; 4]) -> bool {
    p[0] > 240 && p[1] < 20 && p[2] < 20
}

fn is_yellow(p: [u8; 4]) -> bool {
    p[0] > 240 && p[1] > 200 && p[2] < 190
}

#[test]
fn adding_using_and_removing_it() {
    let mut t = Test::new("life");
    std::fs::write(t.folder.join("file.pdf"), common::pdf(&[&["Hello"]])).unwrap();
    t.open("file.pdf");
    assert_eq!(t.notices(), ["file.pdf opens with the extension PDF Reader"]);
    assert!(t.view(|_| ()).is_none());
    // One click adds the extension and opens the file.
    t.click_button();
    t.wait("the file", |t| t.view(|_| ()).is_some());
    t.wait_for_pages();
    assert!(t.count(is_red) > 1000, "the page is not on screen");
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt", "file.pdf"]);
    let process = t.process();
    assert!(is_running(process));

    // Removing it takes a second step. The tab stays and says what is missing.
    t.keys("ctrl-shift-x");
    assert!(t.offered()[0].starts_with("PDF Reader"), "{:?}", t.offered());
    t.screenshot();
    t.keys("enter");
    assert_eq!(t.offered(), ["Remove PDF Reader", "Keep it as it is"]);
    t.keys("enter");
    assert!(!is_running(process));
    assert_eq!(t.view(|v| v.problem()).unwrap().unwrap(), "PDF Reader is needed to show this file.");
    assert!(!t.store().get("pdf-reader").unwrap().is_usable());

    // And back again, from the list.
    t.keys("ctrl-shift-x enter");
    t.wait_for_pages();
    let process = t.process();
    // Without a tab that needs it, it does not run.
    t.keys("ctrl-w");
    assert!(!is_running(process));
    t.keys("ctrl-shift-t");
    t.wait_for_pages();
    assert_ne!(t.process(), process);
}

#[test]
fn moving_through_a_long_file() {
    let pages = vec![&["Page"][..]; 300];
    let mut t = Test::with("long", "file.pdf", &common::pdf(&pages));
    t.wait_for_pages();
    assert_eq!((t.page(), t.view(Viewer::page_count)), (1, Some(300)));
    t.keys("end");
    assert_eq!(t.page(), 300);
    t.keys("home pagedown pagedown");
    assert!(t.page() > 1);
    t.keys("ctrl-g 1 5 0 enter");
    assert_eq!(t.page(), 150);
    t.wait("its picture", |t| t.count(is_red) > 1000);
    for _ in 0..20 {
        t.event(PlatformInput::Scroll(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Lines(point(0., -30.)),
            ..Default::default()
        }));
    }
    assert!(t.page() > 160, "{}", t.page());
    t.keys("ctrl-= ctrl-= ctrl-= ctrl-0 ctrl-- ctrl--");
    t.wait("the pictures", |t| t.count(is_red) > 1000);
    assert!(t.view(Viewer::pictures).unwrap() <= 6, "only pages near the view are kept");
    // Another tab needs the memory more.
    t.keys("ctrl-pagedown");
    assert!(t.view(|_| ()).is_none());
    t.keys("ctrl-pagedown");
    assert_eq!(t.view(|v| v.problem()), Some(None));
}

#[test]
fn finding_and_copying_text() {
    let mut t = Test::with(
        "text",
        "file.pdf",
        &common::pdf(&[&["Hello wide world", "world"], &["Nothing"], &["A world more"]]),
    );
    t.wait_for_pages();
    // The page fits its largest size, 5/3 pixels per point, in the middle of the window.
    let left = (900. - 400. * 5. / 3.) / 2.;
    let at = |x: f32, y: f32| (left + x * 5. / 3., TOP + (12. + y) * 5. / 3.);
    t.drag(at(75., 36.), at(75., 36.), 2);
    t.wait("the text", |t| t.view(Viewer::is_reading_text) == Some(false));
    assert_eq!(t.copied(), "Hello");
    t.drag(at(20., 36.), at(142., 36.), 1);
    assert_eq!(t.copied(), "Hello wide");
    t.screenshot();
    t.keys("ctrl-a");
    assert_eq!(t.copied(), "Hello wide world\nworld\nNothing\nA world more");

    t.keys("escape ctrl-f");
    t.type_text("world");
    assert_eq!(t.work(|w, _| w.match_count()), 3);
    assert!(t.count(is_yellow) > 300, "the match is not marked");
    t.keys("enter enter");
    assert_eq!(t.page(), 3);
    t.keys("enter");
    assert_eq!(t.page(), 1);
    t.keys("escape");
    assert_eq!(t.copied(), "world");
}

#[test]
fn nothing_changes_the_file() {
    let content = common::pdf(&[&["Hello world"]]);
    let mut t = Test::with("read-only", "file.pdf", &content);
    t.wait_for_pages();
    t.keys("ctrl-a");
    t.wait("the text", |t| t.view(Viewer::is_reading_text) == Some(false));
    // Typing, deleting, line commands, comments, replacing, saving and pasting.
    t.keys(
        "x backspace ctrl-v ctrl-shift-k ctrl-/ ctrl-] ctrl-h w o r l d ctrl-alt-enter escape ctrl-z ctrl-s",
    );
    t.keys("ctrl-shift-s ctrl-k s ctrl-i");
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt", "file.pdf"]);
    assert_eq!(std::fs::read(t.folder.join("file.pdf")).unwrap(), content);
    t.keys("ctrl-a");
    assert_eq!(t.copied(), "Hello world");

    // A new version from another program shows with Revert.
    std::fs::write(t.folder.join("file.pdf"), common::pdf(&[&["New"], &["Two"]])).unwrap();
    t.keys("ctrl-k u");
    t.wait("the new version", |t| t.view(Viewer::page_count) == Some(2));
}

#[test]
fn a_password_and_a_crash() {
    let mut t = Test::with("password", "file.pdf", include_bytes!("fixtures/locked.pdf"));
    t.wait("the question", |t| t.view(|v| v.problem()).flatten().is_some());
    assert_eq!(t.view(|v| v.problem()).unwrap().unwrap(), "This file needs a password.");
    t.type_text("wrong");
    t.keys("enter");
    t.wait("the answer", |t| t.view(|v| v.problem()).flatten().is_some_and(|p| p.contains("not the")));
    t.screenshot();
    t.keys("ctrl-a");
    t.type_text("secret");
    t.keys("enter");
    t.wait_for_pages();

    // The editor goes on without it, and starts it again on request.
    let process = t.process();
    std::process::Command::new("kill").args(["-9", &process.to_string()]).status().unwrap();
    t.keys("ctrl-= ctrl-=");
    t.wait("the message", |t| t.view(|v| v.problem()).flatten().is_some_and(|p| p.contains("stopped")));
    t.click_button();
    t.wait_for_pages();
    assert_ne!(t.process(), process);
}

#[test]
fn a_file_that_is_no_pdf() {
    let mut t = Test::with("broken", "file.pdf", b"hello");
    t.wait("the reason", |t| t.view(|v| v.problem()).flatten().is_some());
    let problem = t.view(|v| v.problem()).unwrap().unwrap();
    assert!(problem.contains("not a PDF file"), "{problem}");
    t.screenshot();
    t.keys("ctrl-w");
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt"]);
}

/// Files on a host are copied here to be shown, and the copy goes away with the tab.
#[test]
fn a_file_on_a_host() {
    let mut t = Test::with("host", "file.pdf", &common::pdf(&[&["From afar"]]));
    t.wait_for_pages();
    t.keys("ctrl-w");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/app/tests/fixtures/ssh");
    let workspace = t.workspace.clone();
    t.cx.update(|cx| workspace.update(cx, |w, _| w.use_ssh(fixture, "/dev/null".into())));
    t.keys("ctrl-alt-o");
    t.type_text("box");
    t.keys("enter");
    t.wait("the host's files", |t| t.work(|w, _| w.picker().is_some()));
    let path = t.folder.join("file.pdf").canonicalize().unwrap();
    t.type_text(path.to_str().unwrap());
    t.keys("enter");
    t.wait("the file", |t| t.view(|_| ()).is_some());
    t.wait_for_pages();
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt", "file.pdf"]);
    t.keys("ctrl-w");
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt"]);
}

/// Shows any file: `PDF=path SCREENSHOTS=folder cargo test ... -- --ignored --nocapture`.
#[test]
#[ignore = "needs a file"]
fn a_real_file() {
    let content = std::fs::read(std::env::var("PDF").unwrap()).unwrap();
    let start = Instant::now();
    let mut t = Test::with("real", "file.pdf", &content);
    t.wait_for_pages();
    println!("first page after {:?}", start.elapsed());
    t.keys("pagedown pagedown pagedown");
    t.screenshot();
    let start = Instant::now();
    t.keys("ctrl-f t h e");
    t.wait("the text", |t| t.view(Viewer::is_reading_text) == Some(false));
    let count = t.work(|w, _| w.match_count());
    println!("text of {:?} pages after {:?}, {count} matches", t.view(Viewer::page_count), start.elapsed());
    t.screenshot();
    t.keys("end");
    t.wait("the last page", |t| t.view(Viewer::pictures).unwrap() > 0);
    t.screenshot();
}
