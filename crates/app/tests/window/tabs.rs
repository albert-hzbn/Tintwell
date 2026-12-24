//! Tabs, split views, and the questions before closing.

use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px};
use testing::{TOP, Test};

#[test]
fn the_question_before_closing() {
    let mut t = Test::new("closing", "main.rs", "fn main() {}\n");
    t.keys("x ctrl-n y ctrl-n z ctrl-q");
    t.screenshot();
    let asking = |t: &mut Test| t.work(|w, _| w.question().is_some());
    assert!(asking(&mut t));
    // The files are listed above the buttons, in the middle of the window.
    t.click_at(330., 262.);
    assert!(!asking(&mut t), "clicking a file goes there");
    t.keys("!");
    assert_eq!(t.text(), "y!");
    t.keys("ctrl-q");
    t.click_button();
    assert!(!asking(&mut t), "a new file needs a place first");
    assert_eq!(t.on_disk("main.rs"), "xfn main() {}\n");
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
    let panes = |t: &mut Test| t.work(|w, _| w.panes());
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
    t.click_at(200., 200.);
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

#[test]
fn window_buttons() {
    let mut t = Test::new("buttons", "a.txt", "");
    t.change(|w, _, _| w.always_draw_frame());
    t.keys("x");
    t.screenshot();
    // The close button asks about unsaved changes, so the window stays for now.
    t.click_at(880., 13.);
    assert_eq!(t.text(), "x");
}

#[test]
fn closing_several_tabs() {
    let mut t = Test::new("close-tabs", "a.txt", "a\n");
    for name in ["b.txt", "c.txt", "d.txt", "e.txt"] {
        std::fs::write(t.folder.join(name), name).unwrap();
        t.open(name);
    }
    // The menu is about the tab that was clicked, which is the third.
    let (x, y) = (300., TOP - 18.);
    t.press(gpui::MouseButton::Right, x, y);
    t.screenshot();
    assert_eq!(t.text(), "c.txt");
    t.keys("escape");
    t.choose(x, y, "Close Tabs to the Right");
    assert_eq!(t.titles(), ["a.txt", "b.txt", "c.txt"]);
    t.choose(x, y, "Copy Relative Path");
    assert_eq!(t.clipboard(), "c.txt");
    t.choose(x, y, "Close Tabs to the Left");
    assert_eq!(t.titles(), ["c.txt"]);
    t.open("a.txt");
    t.open("b.txt");
    t.keys("x ctrl-k w");
    assert_eq!(t.titles(), ["b.txt •"], "only what is saved goes");
    t.open("a.txt");
    // Those with changes ask first.
    t.keys("ctrl-k t");
    assert!(t.work(|w, _| w.question().is_some()));
    t.keys("escape");
    assert_eq!(t.titles().len(), 2);
    t.open("b.txt");
    t.keys("ctrl-k t");
    assert_eq!(t.titles(), ["b.txt •"]);
}
