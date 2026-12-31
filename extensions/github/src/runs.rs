//! What GitHub's Actions have run, and why something failed.

use extension::{
    board::{Board, Button, Part, Row},
    form::Ink,
};
use serde_json::Value;

use crate::{
    desk::{Desk, Page},
    looks::{self, ago, list, outcome, text},
    run::{gh, gh_json},
};

/// How often to look while something runs, in milliseconds.
const AGAIN: u32 = 15_000;

fn is_going_on(run: &Value) -> bool {
    text(run, "status") != "completed"
}

fn again(is_needed: bool) -> Option<(String, u32)> {
    is_needed.then(|| ("refresh".to_owned(), AGAIN))
}

pub fn all(desk: &Desk) -> Result<Board, String> {
    let fields = "--json=databaseId,displayTitle,workflowName,status,conclusion,headBranch,createdAt";
    let all = gh_json(&["run", "list", &desk.repo(), "--limit=50", fields])?;
    let all = all.as_array().map_or(&[][..], Vec::as_slice);
    let mut parts =
        vec![Part::Buttons(vec![Button::new("refresh", "Refresh"), Button::new("web", "Open in Browser")])];
    for run in all {
        let Some(id) = run["databaseId"].as_u64() else { continue };
        let (mark, word) = outcome(text(run, "status"), text(run, "conclusion"));
        parts.push(Part::Row(Row {
            id: Page::Run(id).id(),
            mark,
            name: text(run, "displayTitle").to_owned(),
            about: format!("{} on {}", text(run, "workflowName"), text(run, "headBranch")),
            label: format!("{word} · {}", ago(text(run, "createdAt"))),
        }));
    }
    if all.is_empty() {
        parts.push(Part::Heading("Nothing has run yet".into()));
    }
    let again = again(all.iter().any(is_going_on));
    Ok(Board { title: format!("Actions of {}", desk.remotes[0].full()), parts, again, ..Board::default() })
}

pub fn one(desk: &Desk, id: u64) -> Result<Board, String> {
    let fields = "--json=displayTitle,workflowName,status,conclusion,headBranch,createdAt,jobs";
    let run = gh_json(&["run", "view", &id.to_string(), &desk.repo(), fields])?;
    let (mark, word) = outcome(text(&run, "status"), text(&run, "conclusion"));
    let mut buttons = vec![];
    if mark == Ink::Bad {
        buttons.push(Button::new(Page::Log(id).id(), "Show Why It Failed"));
        let question = "Run the jobs that failed again on GitHub?";
        buttons.push(Button::new(format!("rerun {id}"), "Run Failed Jobs Again").asking(question));
    }
    buttons.extend([Button::new("refresh", "Refresh"), Button::new("web", "Open in Browser")]);
    let about = format!("{} on {}", text(&run, "workflowName"), text(&run, "headBranch"));
    let label = ago(text(&run, "createdAt"));
    let mut parts =
        vec![Part::Row(Row { mark, name: word, about, label, ..Row::default() }), Part::Buttons(buttons)];
    for job in list(&run, "jobs") {
        parts.push(Part::Heading(text(job, "name").to_owned()));
        for step in list(job, "steps") {
            let (mark, label) = outcome(text(step, "status"), text(step, "conclusion"));
            parts.push(Part::Row(Row { mark, name: text(step, "name").to_owned(), label, ..Row::default() }));
        }
    }
    let title = text(&run, "displayTitle").to_owned();
    Ok(Board { title, parts, again: again(is_going_on(&run)), ..Board::default() })
}

pub fn log(desk: &Desk, id: u64) -> Result<Board, String> {
    let log = gh(None, &["run", "view", &id.to_string(), &desk.repo(), "--log-failed"], "")?;
    let mut parts = vec![Part::Buttons(vec![Button::new("web", "Open in Browser")])];
    let lines = looks::log(&log);
    if lines.is_empty() {
        parts.push(Part::Heading("There is no log of steps that failed".into()));
    }
    parts.extend(lines);
    Ok(Board { title: "Log of what failed".into(), parts, ..Board::default() })
}
