//! Knows which page is shown, and does what is pressed on it.

use std::path::{Path, PathBuf};

use extension::{
    board::{Board, Button, Part, Press},
    form::Note,
};

use crate::{
    lists, new,
    repository::{self, Remote},
    run::gh,
    runs, talk,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Pulls,
    Issues,
    Runs,
    Pull(u64),
    /// What a pull request changes.
    Changes(u64),
    Issue(u64),
    Run(u64),
    Log(u64),
    NewPull,
    NewIssue,
}

impl Page {
    /// The page that a row, a button or a tab leads to.
    fn read(id: &str) -> Option<Page> {
        let (name, number) = id.split_once(' ').unwrap_or((id, ""));
        let number = number.parse();
        Some(match (name, number) {
            ("pulls", _) => Page::Pulls,
            ("issues", _) => Page::Issues,
            ("runs", _) => Page::Runs,
            ("new-pull", _) => Page::NewPull,
            ("new-issue", _) => Page::NewIssue,
            ("pull", Ok(number)) => Page::Pull(number),
            ("changes", Ok(number)) => Page::Changes(number),
            ("issue", Ok(number)) => Page::Issue(number),
            ("run", Ok(number)) => Page::Run(number),
            ("log", Ok(number)) => Page::Log(number),
            _ => return None,
        })
    }

    pub fn id(self) -> String {
        match self {
            Page::Pulls => "pulls".into(),
            Page::Issues => "issues".into(),
            Page::Runs => "runs".into(),
            Page::NewPull => "new-pull".into(),
            Page::NewIssue => "new-issue".into(),
            Page::Pull(number) => format!("pull {number}"),
            Page::Changes(number) => format!("changes {number}"),
            Page::Issue(number) => format!("issue {number}"),
            Page::Run(number) => format!("run {number}"),
            Page::Log(number) => format!("log {number}"),
        }
    }

    /// The tab that it belongs to.
    fn tab(self) -> Page {
        match self {
            Page::Pulls | Page::Pull(_) | Page::Changes(_) | Page::NewPull => Page::Pulls,
            Page::Issues | Page::Issue(_) | Page::NewIssue => Page::Issues,
            Page::Runs | Page::Run(_) | Page::Log(_) => Page::Runs,
        }
    }

    /// Where it is on GitHub, after the address of the repository.
    fn address(self) -> String {
        match self {
            Page::Pulls | Page::NewPull => "pulls".into(),
            Page::Issues | Page::NewIssue => "issues".into(),
            Page::Runs => "actions".into(),
            Page::Pull(number) => format!("pull/{number}"),
            Page::Changes(number) => format!("pull/{number}/files"),
            Page::Issue(number) => format!("issues/{number}"),
            Page::Run(number) | Page::Log(number) => format!("actions/runs/{number}"),
        }
    }
}

/// What something that was done leads to.
pub struct Outcome {
    pub page: Page,
    pub said: String,
    /// Fields that were used.
    pub clear: Vec<String>,
    pub has_changed_files: bool,
}

pub struct Desk {
    pub folder: PathBuf,
    /// Where it is on GitHub, the repository that others work on first.
    pub remotes: Vec<Remote>,
    page: Page,
    /// The pages that led to this one.
    before: Vec<Page>,
    /// What is searched for among pull requests, and among issues.
    pub wanted: [String; 2],
    last: Option<Board>,
}

pub fn text_of<'a>(press: &'a Press, id: &str) -> &'a str {
    press.texts.iter().find(|(name, _)| name == id).map_or("", |(_, text)| text.trim())
}

impl Desk {
    pub fn new(folder: &Path) -> Desk {
        Desk {
            folder: folder.to_owned(),
            remotes: vec![],
            page: Page::Pulls,
            before: vec![],
            wanted: ["is:open".into(), "is:open".into()],
            last: None,
        }
    }

    /// The repository, as `gh` wants it.
    pub fn repo(&self) -> String {
        format!("--repo={}", self.remotes.first().map(Remote::full).unwrap_or_default())
    }

    /// Does what was pressed, and shows the page that comes then.
    pub fn press(&mut self, press: &Press) -> Board {
        self.answer(press).unwrap_or_else(|reason| self.complain(reason))
    }

    fn answer(&mut self, press: &Press) -> Result<Board, String> {
        // It may have been published since the last time.
        self.remotes = repository::remotes(&self.folder)?;
        let (name, rest) = press.id.split_once(' ').unwrap_or((&press.id, ""));
        match name {
            "" | "refresh" => return self.show(self.page),
            "back" => {
                let page = self.before.pop().unwrap_or_else(|| self.page.tab());
                let shown = self.show(page);
                if shown.is_err() {
                    self.before.push(page);
                }
                return shown;
            }
            "web" => {
                let mut board = self.last.clone().ok_or("There is no page yet")?;
                let repository = self.remotes[0].full();
                board.show = format!("https://github.com/{repository}/{}", self.page.address());
                (board.note, board.clear, board.has_changed_files) = (None, vec![], false);
                return Ok(board);
            }
            "search" => {
                let which = (rest == "issues") as usize;
                self.wanted[which] = text_of(press, &format!("search-{rest}")).to_owned();
                return self.show([Page::Pulls, Page::Issues][which]);
            }
            _ => {}
        }
        if let Some(page) = Page::read(&press.id) {
            let from = self.page;
            let board = self.show(page)?;
            if page == page.tab() {
                self.before.clear();
            } else if page != from {
                self.before.push(from);
            }
            return Ok(Board { back: self.back(), ..board });
        }
        let done = self.act(name, rest, press)?;
        let is_other = done.page != self.page;
        let mut board = match self.show(done.page) {
            Ok(board) => board,
            // It is done all the same, and must not be done again.
            Err(reason) => {
                self.complain(format!("{}. The page cannot be brought up to date: {reason}", done.said))
            }
        };
        if is_other {
            self.before = vec![done.page.tab()];
            board.back = self.back();
        }
        board.note.get_or_insert(Note { text: done.said, is_problem: false });
        board.clear = done.clear;
        board.has_changed_files = done.has_changed_files;
        Ok(board)
    }

    fn act(&mut self, name: &str, rest: &str, press: &Press) -> Result<Outcome, String> {
        let repo = self.repo();
        let number = || rest.parse::<u64>().map_err(|_| format!("Nothing is known about \"{}\"", press.id));
        let here = |page: Page, said: String| Outcome { page, said, clear: vec![], has_changed_files: false };
        match name {
            "comment-pull" | "comment-issue" => {
                let (kind, page) = match name {
                    "comment-pull" => ("pr", Page::Pull(number()?)),
                    _ => ("issue", Page::Issue(number()?)),
                };
                let field = format!("comment {rest}");
                let words = text_of(press, &field);
                if words.is_empty() {
                    return Err("Write something first".into());
                }
                gh(None, &[kind, "comment", rest, &repo, "--body-file=-"], words)?;
                Ok(Outcome { clear: vec![field], ..here(page, "Your comment is on GitHub".into()) })
            }
            "approve" => {
                let page = Page::Pull(number()?);
                gh(None, &["pr", "review", rest, &repo, "--approve"], "")?;
                Ok(here(page, format!("You have approved #{rest}")))
            }
            "check-out" => {
                let page = Page::Pull(number()?);
                gh(Some(&self.folder), &["pr", "checkout", rest, &repo], "")?;
                let branch = repository::branch(&self.folder).unwrap_or_default();
                let said = format!("The folder is on the branch {branch} now");
                Ok(Outcome { has_changed_files: true, ..here(page, said) })
            }
            "rerun" => {
                let page = Page::Run(number()?);
                gh(None, &["run", "rerun", rest, &repo, "--failed"], "")?;
                Ok(here(page, "The jobs that failed run again".into()))
            }
            "create-pull" => new::create_pull(self, press),
            "create-issue" => new::create_issue(self, press),
            _ => Err(format!("Nothing is known about \"{}\"", press.id)),
        }
    }

    fn back(&self) -> String {
        if self.before.is_empty() { String::new() } else { "back".into() }
    }

    fn tabs() -> Vec<Button> {
        let tab = |page: Page, name: &str| Button::new(page.id(), name);
        vec![tab(Page::Pulls, "Pull Requests"), tab(Page::Issues, "Issues"), tab(Page::Runs, "Actions")]
    }

    /// Gets a page from GitHub, and stays where it was if that does not work.
    fn show(&mut self, page: Page) -> Result<Board, String> {
        let mut board = match page {
            Page::Pulls => lists::pulls(self)?,
            Page::Issues => lists::issues(self)?,
            Page::Runs => runs::all(self)?,
            Page::Pull(number) => talk::pull(self, number)?,
            Page::Changes(number) => talk::changes(self, number)?,
            Page::Issue(number) => talk::issue(self, number)?,
            Page::Run(number) => runs::one(self, number)?,
            Page::Log(number) => runs::log(self, number)?,
            Page::NewPull => new::pull(self)?,
            Page::NewIssue => new::issue(),
        };
        self.page = page;
        board.page = page.id();
        board.tabs = Self::tabs();
        board.tab = page.tab().id();
        board.back = self.back();
        self.last = Some(board.clone());
        Ok(board)
    }

    /// The page as it was, with what went wrong. So nothing is lost that was typed on it.
    fn complain(&self, reason: String) -> Board {
        let note = Some(Note { text: reason, is_problem: true });
        match self.last.clone() {
            Some(board) => Board { note, again: None, back: self.back(), ..board },
            None => Board {
                page: "start".into(),
                title: "GitHub".into(),
                parts: vec![Part::Buttons(vec![Button::new("refresh", "Try Again")])],
                note,
                ..Board::default()
            },
        }
    }
}
