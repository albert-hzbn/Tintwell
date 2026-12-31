//! One pull request or issue, with what people say about it.

use extension::{
    board::{Board, Button, Field, Part, Row},
    form::Ink,
};
use serde_json::Value;

use crate::{
    desk::{Desk, Page},
    looks::{ago, author, checks, comparison, list, state, text},
    run::{gh, gh_json},
};

fn words(about: String, body: &str) -> Part {
    let mut blocks = markdown::blocks(body, |_| None);
    if blocks.is_empty() {
        blocks = markdown::blocks("*Nothing was written*", |_| None);
    }
    Part::Words { about, blocks }
}

/// The first text, the comments and the reviews, in the order in which they were written.
fn said(value: &Value) -> Vec<Part> {
    let written = ago(text(value, "createdAt"));
    let first = words(format!("{} wrote {written}", author(value)), text(value, "body"));
    let comments = list(value, "comments").iter().map(|one| (text(one, "createdAt"), "wrote", one));
    let reviews = list(value, "reviews").iter().filter_map(|one| {
        let did = match text(one, "state") {
            "APPROVED" => "approved this",
            "CHANGES_REQUESTED" => "wants changes",
            // Only holds remarks on lines, which are not here.
            "COMMENTED" if text(one, "body").is_empty() => return None,
            "COMMENTED" => "reviewed this",
            _ => return None,
        };
        Some((text(one, "submittedAt"), did, one))
    });
    let mut all: Vec<_> = comments.chain(reviews).collect();
    // These times sort like texts.
    all.sort_by_key(|(at, ..)| *at);
    let others = all.into_iter().map(|(at, did, one)| {
        let about = format!("{} {did} {}", author(one), ago(at));
        match text(one, "body") {
            "" => Part::Row(Row { mark: Ink::Accent, name: about, ..Row::default() }),
            body => words(about, body),
        }
    });
    std::iter::once(first).chain(others).collect()
}

fn answer(kind: &str, number: u64) -> [Part; 2] {
    let send = format!("comment-{kind} {number}");
    let field = Field {
        id: format!("comment {number}"),
        name: "Comment".into(),
        hint: "Markdown works. Ctrl+Enter sends it, for all who can see this repository.".into(),
        is_long: true,
        is_draft: true,
        enter: send.clone(),
        ..Field::default()
    };
    [Part::Field(field), Part::Buttons(vec![Button::new(send, "Send Comment")])]
}

pub fn pull(desk: &Desk, number: u64) -> Result<Board, String> {
    let fields = "number,title,author,body,state,isDraft,createdAt,baseRefName,headRefName,additions,deletions,\
        changedFiles,comments,reviews,statusCheckRollup,mergeable";
    let value = gh_json(&["pr", "view", &number.to_string(), &desk.repo(), &format!("--json={fields}")])?;
    let (mark, word) = state(&value);
    let is_open = text(&value, "state") == "OPEN";
    let conflict = match text(&value, "mergeable") {
        "CONFLICTING" if is_open => ", and conflicts with it",
        _ => "",
    };
    let (head, base) = (text(&value, "headRefName"), text(&value, "baseRefName"));
    let mut parts = vec![Part::Row(Row {
        mark,
        name: format!("{word}: {head} into {base}{conflict}"),
        ..Row::default()
    })];
    let mut buttons = vec![Button::new(Page::Changes(number).id(), "Show Changes")];
    let question = format!(
        "Switch your folder to the branch of #{number}? Changes without a commit stay, or Git refuses."
    );
    buttons.push(Button::new(format!("check-out {number}"), "Check Out").asking(question));
    if is_open {
        let question = format!("Approve #{number} in your name? Everybody who can see it will know.");
        buttons.push(Button::new(format!("approve {number}"), "Approve").asking(question));
    }
    buttons.extend([Button::new("refresh", "Refresh"), Button::new("web", "Open in Browser")]);
    parts.push(Part::Buttons(buttons));
    parts.push(Part::Row(Row {
        id: Page::Changes(number).id(),
        mark: Ink::Accent,
        name: match value["changedFiles"].as_u64().unwrap_or(0) {
            1 => "1 file is changed".into(),
            count => format!("{count} files are changed"),
        },
        label: format!("+{} −{}", value["additions"], value["deletions"]),
        ..Row::default()
    }));
    let checks = checks(list(&value, "statusCheckRollup"));
    if !checks.is_empty() {
        parts.push(Part::Heading("Checks".into()));
        parts.extend(checks);
    }
    parts.push(Part::Heading("Conversation".into()));
    parts.extend(said(&value));
    parts.extend(answer("pull", number));
    Ok(Board { title: format!("#{number} {}", text(&value, "title")), parts, ..Board::default() })
}

pub fn changes(desk: &Desk, number: u64) -> Result<Board, String> {
    let diff = gh(None, &["pr", "diff", &number.to_string(), &desk.repo(), "--color=never"], "")?;
    let mut parts = vec![Part::Buttons(vec![Button::new("web", "Open in Browser")])];
    let files = comparison(&diff);
    if files.is_empty() {
        parts.push(Part::Heading("Nothing is changed".into()));
    }
    parts.extend(files);
    Ok(Board { title: format!("Changes of #{number}"), parts, ..Board::default() })
}

pub fn issue(desk: &Desk, number: u64) -> Result<Board, String> {
    let fields = "--json=number,title,author,body,state,createdAt,comments";
    let value = gh_json(&["issue", "view", &number.to_string(), &desk.repo(), fields])?;
    let (mark, word) = state(&value);
    let mut parts = vec![
        Part::Row(Row { mark, name: word.into(), ..Row::default() }),
        Part::Buttons(vec![Button::new("refresh", "Refresh"), Button::new("web", "Open in Browser")]),
    ];
    parts.extend(said(&value));
    parts.extend(answer("issue", number));
    Ok(Board { title: format!("#{number} {}", text(&value, "title")), parts, ..Board::default() })
}
