//! Writing a new pull request or issue.

use extension::board::{Board, Button, Field, Part, Press};

use crate::{
    desk::{Desk, Outcome, Page, text_of},
    looks::text,
    repository::{Remote, branch},
    run::{gh, gh_json, git},
};

fn field(id: &str, name: &str, value: &str) -> Field {
    Field { id: id.into(), name: name.into(), value: value.into(), is_draft: true, ..Field::default() }
}

/// Where the user pushes to: their own copy, if there is one.
fn own(desk: &Desk) -> &Remote {
    desk.remotes.iter().find(|remote| remote.name == "origin").unwrap_or(&desk.remotes[0])
}

/// Whether the last commit is on GitHub, as far as this folder knows.
fn is_pushed(desk: &Desk, branch: &str) -> bool {
    let there = format!("refs/remotes/{}/{branch}", own(desk).name);
    let (here, there) = (
        git(&desk.folder, &["rev-parse", "--verify", "--quiet", "HEAD"]),
        git(&desk.folder, &["rev-parse", "--verify", "--quiet", &there]),
    );
    here.is_ok() && here == there
}

pub fn pull(desk: &Desk) -> Result<Board, String> {
    let branch = branch(&desk.folder)?;
    let about = gh_json(&["repo", "view", &desk.remotes[0].full(), "--json=defaultBranchRef"])?;
    let base = text(&about["defaultBranchRef"], "name");
    if branch == base && own(desk).owner == desk.remotes[0].owner {
        return Err(format!(
            "Your folder is on {base}, and a pull request needs a branch of its own. Make one in the terminal: \
             git switch -c NAME"
        ));
    }
    let title = git(&desk.folder, &["log", "-1", "--format=%s"]).unwrap_or_default();
    let body = git(&desk.folder, &["log", "-1", "--format=%b"]).unwrap_or_default();
    let push = match is_pushed(desk, &branch) {
        true => String::new(),
        false => format!("Push {branch} to {} and open", own(desk).full()),
    };
    let start = if push.is_empty() { "Open" } else { &push };
    let question = format!("{start} a pull request in {}, for all who can see it?", desk.remotes[0].full());
    let long = Field { is_long: true, ..field(&format!("pull-body {branch}"), "Description", &body) };
    let parts = vec![
        Part::Heading(format!("From {branch}, with what is committed")),
        Part::Field(field("pull-base", "Into the branch", base)),
        Part::Field(field(&format!("pull-title {branch}"), "Title", &title)),
        Part::Field(long),
        Part::Buttons(vec![Button::new("create-pull", "Create Pull Request").asking(question)]),
    ];
    Ok(Board { title: "New pull request".into(), parts, ..Board::default() })
}

pub fn create_pull(desk: &Desk, press: &Press) -> Result<Outcome, String> {
    let branch = branch(&desk.folder)?;
    let fields = [format!("pull-title {branch}"), format!("pull-body {branch}")];
    if !press.texts.iter().any(|(id, _)| *id == fields[0]) {
        return Err(format!("Your folder is on the branch {branch} now. Start again with New Pull Request"));
    }
    let (title, base) = (text_of(press, &fields[0]), text_of(press, "pull-base"));
    if title.is_empty() || base.is_empty() {
        return Err("A title and a branch to go into are needed".into());
    }
    let own = own(desk);
    if !is_pushed(desk, &branch) {
        let target = format!("HEAD:refs/heads/{branch}");
        git(&desk.folder, &["push", "--set-upstream", &own.name, &target]).map_err(|reason| {
            format!("Not pushed, so there is no pull request. Try \"git push\" in the terminal. Git says: {reason}")
        })?;
    }
    let head = match own.owner == desk.remotes[0].owner {
        true => format!("--head={branch}"),
        false => format!("--head={}:{branch}", own.owner),
    };
    let (title, base) = (format!("--title={title}"), format!("--base={base}"));
    let args = ["pr", "create", &desk.repo(), &head, &base, &title, "--body-file=-"];
    let address = gh(None, &args, text_of(press, &fields[1]))?;
    let page = number_of(&address).map_or(Page::Pulls, Page::Pull);
    let said = "Your pull request is on GitHub".to_owned();
    Ok(Outcome { page, said, clear: fields.into(), has_changed_files: false })
}

pub fn issue() -> Board {
    let parts = vec![
        Part::Field(field("issue-title", "Title", "")),
        Part::Field(Field {
            is_long: true,
            hint: "Markdown works.".into(),
            ..field("issue-body", "Description", "")
        }),
        Part::Buttons(vec![
            Button::new("create-issue", "Create Issue")
                .asking("Open this issue, for all who can see the repository?"),
        ]),
    ];
    Board { title: "New issue".into(), parts, ..Board::default() }
}

pub fn create_issue(desk: &Desk, press: &Press) -> Result<Outcome, String> {
    let title = text_of(press, "issue-title");
    if title.is_empty() {
        return Err("A title is needed".into());
    }
    let title = format!("--title={title}");
    let args = ["issue", "create", &desk.repo(), &title, "--body-file=-"];
    let address = gh(None, &args, text_of(press, "issue-body"))?;
    let page = number_of(&address).map_or(Page::Issues, Page::Issue);
    let clear = vec!["issue-title".into(), "issue-body".into()];
    Ok(Outcome { page, said: "Your issue is on GitHub".into(), clear, has_changed_files: false })
}

/// The number at the end of the address that `gh` prints last.
fn number_of(printed: &str) -> Option<u64> {
    printed.lines().rfind(|line| line.starts_with("https://"))?.rsplit('/').next()?.trim().parse().ok()
}
