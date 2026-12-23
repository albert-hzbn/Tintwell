//! Shows Jupyter notebooks, lets the user change them, and runs their Python code. Nothing but Python has to
//! be installed for that, here or on a host.

mod book;
mod desk;
mod words;

use desk::Desk;
use extension::{Answer, Ask, Session, Text, serve};

fn main() {
    serve(view);
}

fn view(session: Session) {
    // Files beside a copy from a host are not here.
    let folder = session.path.parent().filter(|_| session.beside.is_none()).map(Into::into);
    let mut desk = Desk::new(folder);
    session.show_notebook(move |ask| match ask {
        Ask::Work(work) => match desk.work(work) {
            Ok(notebook) => Answer::Notebook(Box::new(notebook)),
            Err(reason) => Answer::failed(reason),
        },
        Ask::Text { .. } => Answer::Text(Text::default()),
        _ => Answer::failed("not supported"),
    });
}

#[cfg(test)]
mod tests;
