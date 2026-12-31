//! Shows the pull requests, issues and Actions of a repository on GitHub. All of it goes through GitHub's own
//! program `gh`, which keeps the login: this extension never sees it.

mod desk;
mod lists;
mod looks;
mod new;
mod repository;
mod run;
mod runs;
mod talk;

use desk::Desk;
use extension::{Answer, Ask, Session, Text, serve};

fn main() {
    serve(view);
}

fn view(session: Session) {
    let mut desk = Desk::new(session.path);
    session.show_board(move |ask| match ask {
        Ask::Press(press) => Answer::Board(Box::new(desk.press(&press))),
        Ask::Text { .. } => Answer::Text(Text::default()),
        _ => Answer::failed("not supported"),
    });
}
