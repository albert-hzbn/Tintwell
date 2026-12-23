//! Changing notebooks without a Python.

use extension::notebook::{Act, Block, Cell, Kind, Notebook, Shown, State, Work};
use serde_json::{Value, json};

use super::desk::Desk;

const PHASE: &str = include_str!("../tests/fixtures/phase.ipynb");

fn act(desk: &mut Desk, acts: Vec<Act>) -> Notebook {
    desk.work(Work { text: None, acts }).unwrap()
}

fn open(text: &str) -> (Desk, Notebook) {
    let mut desk = Desk::new(None);
    let book = desk.work(Work { text: Some(text.into()), acts: vec![] }).unwrap();
    (desk, book)
}

fn heard(desk: &mut Desk, messages: &[Value]) -> Notebook {
    act(desk, vec![Act::Heard { lines: messages.iter().map(Value::to_string).collect() }])
}

fn printed(cell: &Cell) -> Vec<String> {
    let text = |shown: &Option<Shown>| match shown {
        Some(Shown::Text { text, .. }) => text.clone(),
        Some(Shown::Blocks(blocks)) => format!("{} blocks", blocks.len()),
        None => "as before".into(),
    };
    cell.outputs.iter().map(|output| text(&output.shown)).collect()
}

#[test]
fn everything_in_a_file_is_shown() {
    let (_, book) = open(PHASE);
    assert_eq!((book.changed.len(), book.can_run, book.language.as_str()), (4, true, "python"));
    assert!(book.text.is_none(), "nobody has changed it");
    let kinds: Vec<_> = book.changed.iter().map(|cell| cell.kind).collect();
    assert_eq!(kinds, [Kind::Words, Kind::Code, Kind::Code, Kind::Raw]);
    assert_eq!(book.changed[0].blocks.len(), 4);
    assert_eq!(
        (book.changed[1].label.as_str(), printed(&book.changed[1])),
        ("[3]", vec!["größe 20".into(), "21".into()])
    );
    let Some(Shown::Blocks(blocks)) = &book.changed[2].outputs[0].shown else { panic!("no picture") };
    assert!(matches!(&blocks[..], [Block::Picture(p)] if (p.width, p.height) == (320., 200.)));
    assert_eq!(printed(&book.changed[2])[1..], ["a\n0  1", "ValueError: no"]);
}

/// Only the lines that belong to a change differ, as in Git.
#[test]
fn files_change_as_little_as_possible() {
    let (mut desk, book) = open(PHASE);
    let cell = book.order[1];
    let new = act(&mut desk, vec![Act::Write { cell, text: "x = 20\nprint('ä', x)\nx + 1".into() }]);
    let text = new.text.unwrap();
    let differs = PHASE.lines().zip(text.lines()).filter(|(a, b)| a != b).count();
    assert_eq!((differs, PHASE.lines().count()), (1, text.lines().count()), "{text}");
    assert!(new.changed.is_empty(), "the editor knows it");
    // And back.
    let new = act(&mut desk, vec![Act::Write { cell, text: book.changed[1].text.clone() }]);
    assert_eq!(new.text.unwrap(), PHASE);
    // Another way to indent stays.
    let value: Value = serde_json::from_str(PHASE).unwrap();
    let wide = serde_json::to_string_pretty(&value).unwrap();
    let (mut desk, book) = open(&wide);
    let new = act(&mut desk, vec![Act::Write { cell: book.order[3], text: "as it was".into() }]);
    assert_eq!(new.text.unwrap(), wide.replace("as it is", "as it was"));
}

#[test]
fn cells_come_move_and_go() {
    let (mut desk, book) = open(PHASE);
    let [a, b, c, d] = book.order[..] else { panic!() };
    let new =
        act(&mut desk, vec![Act::Add { after: Some(a), kind: Kind::Code }, Act::Move { cell: d, up: true }]);
    let e = new.order[1];
    assert_eq!(new.order, [a, e, b, d, c]);
    assert_eq!(new.changed.iter().map(|cell| cell.id).collect::<Vec<_>>(), [e]);
    let new = act(&mut desk, vec![Act::Remove { cell: c }]);
    assert_eq!((new.order, new.chosen), (vec![a, e, b, d], Some(d)));
    let new = act(&mut desk, vec![Act::Change { cell: b, kind: Kind::Words }]);
    assert!(new.changed[0].outputs.is_empty() && !new.text.unwrap().contains("größe 20\\n"));
    // Undoing all of it in the text brings the cells back.
    let new = desk.work(Work { text: Some(PHASE.into()), acts: vec![] }).unwrap();
    assert_eq!((new.order[0], new.order.len(), new.text), (a, 4, None));
    assert!(new.changed.iter().all(|cell| cell.id != a), "it is the same as before");
    let all = new.order.iter().map(|cell| Act::Remove { cell: *cell }).collect();
    assert_eq!(act(&mut desk, all).order.len(), 1, "one always stays");
}

#[test]
fn a_new_file_and_broken_ones() {
    let (mut desk, book) = open("");
    assert_eq!((book.order.len(), book.can_run), (1, true));
    let new = act(&mut desk, vec![Act::Write { cell: book.order[0], text: "1".into() }]);
    let value: Value = serde_json::from_str(&new.text.unwrap()).unwrap();
    assert_eq!((&value["nbformat"], &value["cells"][0]["source"][0]), (&json!(4), &json!("1")));
    for broken in ["{", "[]", "{}", r#"{"nbformat":3,"worksheets":[]}"#, r#"{"nbformat":4,"cells":[1]}"#] {
        assert!(Desk::new(None).work(Work { text: Some(broken.into()), acts: vec![] }).is_err(), "{broken}");
    }
    // Strange parts of a cell do no harm.
    let strange = r#"{"nbformat":4,"cells":[{"cell_type":"code","outputs":[1,{"output_type":"display_data","data":{"image/png":"AAAA"}}]},{}]}"#;
    assert_eq!(open(strange).1.changed.len(), 2);
}

#[test]
fn cells_run_one_after_the_other() {
    let (mut desk, book) = open(PHASE);
    let (b, c) = (book.order[1], book.order[2]);
    let new = act(&mut desk, vec![Act::Run { cells: book.order.clone() }]);
    assert!(new.start.is_some() && new.say.is_empty() && new.state == State::Starting);
    assert!(new.changed.iter().all(|cell| cell.label == "[*]") && new.changed.len() == 2);
    let new = heard(&mut desk, &[json!({"kind": "ready", "version": "3.12"})]);
    assert!(new.say.len() == 1 && new.say[0].contains("größe") && new.program == "Python 3.12");
    let stream = |cell: u64, text: &str| json!({"kind": "output", "cell": cell, "output": {"output_type": "stream", "name": "stdout", "text": text}});
    let started = json!({"kind": "started", "cell": b, "count": 1});
    let new = heard(&mut desk, &[started, stream(b, "10%\r"), stream(b, "20%"), stream(b, "\ra\nb")]);
    assert_eq!((printed(&new.changed[0]), new.text.is_none()), (vec!["a\nb".to_string()], true));
    let value = json!({"kind": "output", "cell": b, "display": "x", "output": {"output_type": "display_data", "data": {"text/plain": "one"}, "metadata": {}}});
    let new = heard(&mut desk, std::slice::from_ref(&value));
    assert_eq!(printed(&new.changed[0]), ["as before", "one"]);
    let mut update = value;
    update["update"] = true.into();
    update["output"]["data"]["text/plain"] = "two".into();
    let new = heard(&mut desk, &[update, json!({"kind": "done", "cell": b, "fine": true})]);
    assert_eq!(printed(&new.changed[0]), ["as before", "two"]);
    assert!(new.text.unwrap().contains("two") && new.say.len() == 1, "the next one runs");
    // A failure ends it all, and so does the end of the program.
    act(&mut desk, vec![Act::Run { cells: vec![b] }]);
    let new = heard(&mut desk, &[json!({"kind": "done", "cell": c, "fine": false})]);
    assert!(
        new.say.is_empty() && new.state == State::Ready && new.changed.iter().all(|cell| !cell.is_running)
    );
    act(&mut desk, vec![Act::Run { cells: vec![b] }]);
    let new = act(&mut desk, vec![Act::Ended { reason: "it was killed".into() }]);
    assert!(new.state == State::Off && printed(&new.changed[0]).last().unwrap().contains("it was killed"));
    // Clearing before the next output, and without waiting.
    act(&mut desk, vec![Act::Run { cells: vec![b] }]);
    heard(
        &mut desk,
        &[json!({"kind": "ready"}), stream(b, "old"), json!({"kind": "clear", "cell": b, "wait": true})],
    );
    let new = heard(&mut desk, &[stream(b, "new")]);
    assert_eq!(printed(&new.changed[0]), ["new"]);
    let new = act(&mut desk, vec![Act::Restart, Act::Clear]);
    assert!(new.stop && new.state == State::Off && !new.text.unwrap().contains("\"new\""));
}
