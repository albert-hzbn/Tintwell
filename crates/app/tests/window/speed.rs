//! How long frames take.

use std::time::Instant;

use gpui::Keystroke;
use testing::Test;

/// Not a pass or fail test of speed, since shared machines vary. Run with `--release --nocapture`.
#[test]
fn frame_times() {
    let line = "    let value = compute(input, 42); // a typical line of code\n";
    let mut t = Test::new("frames", "a.rs", &line.repeat(50_000));
    // Other settings can be compared: `SETTINGS='{ "editor.minimap.enabled": false }'`.
    if let Ok(settings) = std::env::var("SETTINGS") {
        let place = t.folder.join("settings.json");
        std::fs::write(&place, settings).unwrap();
        t.change(|w, _, cx| w.use_settings(place, cx));
    }
    t.keys("ctrl-end up up");
    let mut measure = |name: &str, key: &'static str| {
        let key = Keystroke::parse(key).unwrap();
        let mut colored = vec![];
        let mut times: Vec<_> = (0..501)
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
    // Turned on and off all the time, then once more, so that it is on.
    measure("wrapping", "alt-z");
    measure("wrapped", "x");
}

/// Situations that are hard for an editor. Each is short, so that all take about half a minute with `--release`.
#[test]
#[ignore = "only measures"]
fn hard_situations() {
    let line = "    let value = compute(input, 42); // a typical line of code\n";
    let measure = |t: &mut Test, name: &str, key: &'static str, count: usize| {
        let key = Keystroke::parse(key).unwrap();
        let mut frame = || {
            let start = Instant::now();
            t.cx.update_window(t.window, |_, window, cx| {
                window.dispatch_keystroke(key.clone(), cx);
                window.draw(cx).clear(cx);
            })
            .unwrap();
            let time = start.elapsed();
            t.cx.run_until_parked();
            time
        };
        let mut times: Vec<_> = (0..count).map(|_| frame()).collect();
        times.sort();
        println!("{name:<34} p50 {:>9.2?}  max {:>9.2?}", times[count / 2], times[count - 1]);
    };
    let wanted = std::env::var("ONLY").unwrap_or_default();
    let run =
        |name: &str, content: &str, before: &'static str, keys: &[(&str, &'static str)], count: usize| {
            if !name.contains(&wanted) {
                return;
            }
            let start = Instant::now();
            let mut t = Test::new("hard", "a.rs", content);
            t.draw();
            println!("{name}: opened in {:.2?}", start.elapsed());
            t.keys(before);
            for (what, key) in keys {
                measure(&mut t, &format!("  {what}"), key, count);
            }
        };
    let common =
        [("typing", "x"), ("new line", "enter"), ("moving", "down"), ("page", "pageup"), ("undo", "ctrl-z")];
    run("small", &line.repeat(100), "down down", &common, 101);
    run("100 MB", &line.repeat(1_600_000), "ctrl-end up up", &common, 51);
    run("long line", &format!("{}\n", "word, ".repeat(20_000)), "end", &common, 21);
    run("long line, wrapped", &format!("{}\n", "word, ".repeat(20_000)), "alt-z end", &common, 21);
    run("search, 100 MB", &line.repeat(1_600_000), "ctrl-f v a l u e", &[("typing in the field", "a")], 11);
    // The time that the window waits, and not until the file is on the disk.
    run("saving, small", &line.repeat(100), "x", &[("saving", "ctrl-s")], 21);
    run("saving, 100 MB", &line.repeat(1_600_000), "x", &[("saving", "ctrl-s")], 5);
    let selecting = "ctrl-a alt-shift-i";
    run("2000 cursors", &line.repeat(2_000), selecting, &[("typing", "x"), ("moving", "left")], 11);
    let searching = [("next", "enter"), ("typing in the field", "a"), ("shorter", "backspace")];
    run("search", &line.repeat(200_000), "ctrl-f v a l u e", &searching, 11);
    run("everything selected", &line.repeat(200_000), "ctrl-a", &[("selected", "shift-left")], 51);
    let deep = |i: usize| format!("{}x\n", " ".repeat(1 + i % 40));
    let deep = format!("{}{}", "top\n", (0..50_000).map(deep).collect::<String>());
    run("deep blocks", &deep, "ctrl-end", &[("page", "pageup"), ("typing", "x")], 51);
}

/// How long the window waits for things that are done once, in a large text.
#[test]
#[ignore = "only measures"]
fn single_actions() {
    let line = "    let value = compute(input, 42); // a typical line of code\n";
    let count: usize = std::env::var("LINES").ok().and_then(|n| n.parse().ok()).unwrap_or(200_000);
    let mut t = Test::new("actions", "a.rs", &line.repeat(count));
    let place = t.folder.join("settings.json");
    std::fs::write(&place, r#"{ "files.trimTrailingWhitespace": true }"#).unwrap();
    t.change(|w, _, cx| w.use_settings(place, cx));
    std::fs::write(t.folder.join("b.rs"), line.repeat(count)).unwrap();
    std::fs::write(t.folder.join("c.txt"), format!("{line}\t").repeat(count)).unwrap();
    t.draw();
    let time = |t: &mut Test, name: &str, act: &mut dyn FnMut(&mut Test)| {
        let start = Instant::now();
        act(t);
        let blocked = start.elapsed();
        t.draw();
        println!("{name:<28} blocked {blocked:>10.2?}, done after {:>10.2?}", start.elapsed());
    };
    time(&mut t, "open", &mut |t| {
        let path = t.folder.join("b.rs");
        t.change(|w, window, cx| w.open_path(&path, window, cx));
    });
    t.keys("x");
    time(&mut t, "close without saving", &mut |t| t.quick_keys("ctrl-w ctrl-d"));
    time(&mut t, "open again", &mut |t| {
        let path = t.folder.join("c.txt");
        t.change(|w, window, cx| w.open_path(&path, window, cx));
    });
    t.keys("ctrl-w");
    t.keys("x");
    time(&mut t, "save", &mut |t| t.quick_keys("ctrl-s"));
    t.keys("x");
    time(&mut t, "revert", &mut |t| t.quick_keys("ctrl-k u"));
    t.keys("ctrl-h v a l u e tab w o r d");
    time(&mut t, "replace all", &mut |t| t.quick_keys("ctrl-alt-enter"));
    t.keys("escape");
    time(&mut t, "undo it", &mut |t| t.quick_keys("ctrl-z"));
    time(&mut t, "redo it", &mut |t| t.quick_keys("ctrl-shift-z"));
    time(&mut t, "typing after it", &mut |t| t.quick_keys("x"));
    time(&mut t, "select all", &mut |t| t.quick_keys("ctrl-a"));
    time(&mut t, "copy all", &mut |t| t.quick_keys("ctrl-c"));
    time(&mut t, "comment all", &mut |t| t.quick_keys("ctrl-/"));
    time(&mut t, "undo it", &mut |t| t.quick_keys("ctrl-z"));
    time(&mut t, "indent all", &mut |t| t.quick_keys("ctrl-a tab"));
    time(&mut t, "undo it", &mut |t| t.quick_keys("ctrl-z"));
    time(&mut t, "paste all", &mut |t| t.quick_keys("ctrl-a ctrl-v"));
    time(&mut t, "delete all", &mut |t| t.quick_keys("ctrl-a backspace"));
    time(&mut t, "undo it", &mut |t| t.quick_keys("ctrl-z"));
    time(&mut t, "wrap", &mut |t| t.quick_keys("alt-z"));
    time(&mut t, "go to the end", &mut |t| t.quick_keys("ctrl-end"));
}
