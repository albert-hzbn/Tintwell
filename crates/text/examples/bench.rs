//! Measures buffer latency: `cargo run --release -p text --example bench`

use std::time::{Duration, Instant};
use text::*;

fn measure(name: &str, runs: usize, mut f: impl FnMut(usize)) {
    let mut times: Vec<Duration> = (0..runs)
        .map(|i| {
            let start = Instant::now();
            f(i);
            start.elapsed()
        })
        .collect();
    times.sort();
    let at = |p: f64| times[((runs - 1) as f64 * p) as usize];
    println!("{name:<44} p50 {:>9.1?}  p99 {:>9.1?}  max {:>9.1?}", at(0.5), at(0.99), at(1.0));
}

fn main() {
    let line = "    let value = compute(input, 42); // a typical line\n";
    for lines in [1_000, 50_000, 2_000_000] {
        let text = line.repeat(lines);
        println!("\n{lines} lines, {:.1} MB", text.len() as f64 / 1e6);
        let mut b = Buffer::new("");
        measure("open", 3, |_| b = Buffer::new(&text));
        let middle = lines / 2 * line.len();
        measure("type in the middle", 10_000, |i| {
            b.edit(Author::User, vec![Edit::insert(middle + i, "x")]).unwrap();
        });
        let mut seed = 1u64;
        measure("edit at random places", 100_000, |_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let at = (seed >> 33) as usize % b.len();
            b.edit(Author::User, vec![Edit::insert(at, "y")]).unwrap();
        });
        measure("the same, after 100,000 edits", 10_000, |_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let at = (seed >> 33) as usize % b.len();
            b.edit(Author::User, vec![Edit::insert(at, "z")]).unwrap();
        });
        measure("undo, after 110,000 edits", 100, |_| drop(b.undo()));
        measure("snapshot", 10_000, |_| drop(b.snapshot()));
        let anchors: Vec<_> = (0..1000).map(|i| b.anchor(i * 40, Bias::Left).unwrap()).collect();
        measure("resolve 1,000 anchors", 100, |_| drop(b.resolve(&anchors)));
        let mut overlay = None;
        measure("fork an overlay", 20, |_| overlay = Some(b.fork()));
        let mut overlay = overlay.unwrap();
        let agent = Author::Agent { name: "agent".into(), step: StepId(1) };
        for i in 0..100 {
            overlay.edit(agent.clone(), vec![Edit::new(i * 50..i * 50 + 9, "replaced")]).unwrap();
        }
        measure("merge an overlay of 100 edits", 1, |_| drop(b.merge(&overlay, true).unwrap()));
    }
}
