//! The lists of pull requests and issues.

use extension::board::{Board, Button, Field, Part, Row};
use serde_json::Value;

use crate::{
    desk::{Desk, Page},
    looks::{ago, author, list, state, text},
    run::gh_json,
};

/// The search has to find the others.
const MOST: usize = 50;

/// The field for the search, in the words that GitHub has for it.
fn search(which: &str, wanted: &str) -> Part {
    Part::Field(Field {
        id: format!("search-{which}"),
        hint: "Search as on GitHub, such as is:open author:@me label:bug".into(),
        value: wanted.to_owned(),
        enter: format!("search {which}"),
        ..Field::default()
    })
}

fn labels(value: &Value) -> String {
    let names: Vec<_> = list(value, "labels").iter().map(|label| text(label, "name")).collect();
    names.iter().map(|name| format!(" · {name}")).collect()
}

fn row(value: &Value, page: impl Fn(u64) -> Page) -> Option<Row> {
    let number = value["number"].as_u64()?;
    let (mark, word) = state(value);
    let review = match text(value, "reviewDecision") {
        "APPROVED" => ", approved",
        "CHANGES_REQUESTED" => ", changes wanted",
        _ => "",
    };
    Some(Row {
        id: page(number).id(),
        mark,
        name: text(value, "title").to_owned(),
        about: format!("#{number} by {}{}", author(value), labels(value)),
        label: format!("{word}{review} · {}", ago(text(value, "updatedAt"))),
    })
}

fn board(title: String, all: &Value, page: impl Fn(u64) -> Page, top: Vec<Part>) -> Board {
    let all = all.as_array().map_or(&[][..], Vec::as_slice);
    let mut parts = top;
    parts.extend(all.iter().filter_map(|one| row(one, &page)).map(Part::Row));
    match all.len() {
        0 => parts.push(Part::Heading("Nothing was found".into())),
        MOST => parts.push(Part::Heading(format!("These are the first {MOST}. Search to see others"))),
        _ => {}
    }
    Board { title, parts, ..Board::default() }
}

fn buttons(new: Page, name: &str) -> Part {
    let new = Button::new(new.id(), name);
    Part::Buttons(vec![new, Button::new("refresh", "Refresh"), Button::new("web", "Open in Browser")])
}

fn ask(desk: &Desk, kind: &str, wanted: &str, fields: &str) -> Result<Value, String> {
    let (search, limit) = (format!("--search={wanted}"), format!("--limit={MOST}"));
    gh_json(&[kind, "list", &desk.repo(), "--state=all", &search, &limit, &format!("--json={fields}")])
}

pub fn pulls(desk: &Desk) -> Result<Board, String> {
    let wanted = &desk.wanted[0];
    let all = ask(desk, "pr", wanted, "number,title,author,isDraft,state,updatedAt,reviewDecision,labels")?;
    let top = vec![search("pulls", wanted), buttons(Page::NewPull, "New Pull Request")];
    Ok(board(format!("Pull requests of {}", desk.remotes[0].full()), &all, Page::Pull, top))
}

pub fn issues(desk: &Desk) -> Result<Board, String> {
    let wanted = &desk.wanted[1];
    let all = ask(desk, "issue", wanted, "number,title,author,state,updatedAt,labels")?;
    let top = vec![search("issues", wanted), buttons(Page::NewIssue, "New Issue")];
    Ok(board(format!("Issues of {}", desk.remotes[0].full()), &all, Page::Issue, top))
}
