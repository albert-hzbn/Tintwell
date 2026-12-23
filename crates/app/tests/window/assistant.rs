//! Asking a model and editing with it, with a stand-in for its server.

use std::time::{Duration, Instant};

use testing::{Test, model_server};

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
    patient(&mut t, |t| !t.work(|w, _| w.is_answering()));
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
