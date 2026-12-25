//! Shows AtomForge inside the editor. It draws off-screen, and gets the keys and the mouse from here.

#[cfg(unix)]
mod running;

use extension::{Session, serve};

fn main() {
    serve(view);
}

#[cfg(not(unix))]
fn view(session: Session) {
    session.refuse("AtomForge is not there for this system yet");
}

#[cfg(unix)]
fn view(session: Session) {
    use extension::{Answer, Ask};

    if session.beside.is_some() {
        // What AtomForge saves would only change the copy.
        return session
            .refuse("AtomForge works with files on this computer. Copy the file from the host here first");
    }
    let program = match std::env::current_exe() {
        Ok(this) => this.with_file_name("atomforge").join("bin").join("AtomForge"),
        Err(error) => return session.refuse(error),
    };
    if !program.exists() {
        return session.refuse("AtomForge was not built into this extension");
    }
    // A new file is not there yet, or empty.
    let file = session.path.metadata().is_ok_and(|about| about.is_file() && about.len() > 0);
    let file = file.then_some(session.path);
    // Where AtomForge offers files first.
    let folder = session.path.parent().filter(|folder| folder.is_dir()).unwrap_or("/".as_ref());
    let mut running = match running::Running::start(&program, file, folder) {
        Ok(running) => running,
        Err(error) => return session.refuse(error),
    };
    session.show_program(move |ask| match ask {
        Ask::Drive(drive) => running.drive(&drive).map_or_else(Answer::failed, Answer::Driven),
        _ => Answer::failed("AtomForge has no pages"),
    });
}
