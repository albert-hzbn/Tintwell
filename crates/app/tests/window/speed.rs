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
