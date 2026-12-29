//! Downloads from hosts: asking where to, showing how far they are, and stopping them.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use futures::{
    channel::oneshot,
    future::{self, Either},
};
use gpui::{Context, PathPromptOptions, Window};

use super::{NoticeAction, Workspace, name};
use crate::{
    problem::Severity,
    ssh::{Connection, Download, Downloaded, SshError},
    tree::Root,
};

/// How often the message about a download changes.
const LOOK: Duration = Duration::from_millis(250);

impl Workspace {
    /// Asks for a folder on this computer, and downloads a file or folder of the host into it.
    pub(crate) fn ask_where_to_download(
        &mut self,
        connection: Arc<Connection>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Download Here".into()),
        };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update_in(cx, |this, _, cx| match chosen {
                Ok(Ok(Some(folders))) => {
                    if let Some(folder) = folders.into_iter().next() {
                        this.download_from(connection, path, folder, cx);
                    }
                }
                Ok(Err(error)) => {
                    let text = format!("Cannot show the file dialog: {error}");
                    this.notify(Severity::Error, text, NoticeAction::None, cx);
                }
                _ => {}
            });
        })
        .detach();
    }

    /// Downloads a file or folder of the host that the window works on into a folder of this computer.
    pub fn download(&mut self, path: &str, folder: &Path, cx: &mut Context<Self>) {
        if let Some(connection) = self.connection() {
            self.download_from(connection, path.to_owned(), folder.to_owned(), cx);
        }
    }

    fn download_from(
        &mut self,
        connection: Arc<Connection>,
        path: String,
        folder: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let what = name(path.trim_end_matches('/').as_ref());
        let running = Arc::new(Download::default());
        let (seen, into) = (running.clone(), folder.clone());
        let (sender, mut work) = oneshot::channel();
        // It may take hours, in which others need the threads for short work.
        thread::spawn(move || {
            let root = Root::Remote(connection, String::new());
            let _ = sender.send(root.download(path.as_ref(), &into, &seen));
        });
        cx.spawn(async move |this, cx| {
            let mut notice = None;
            let done = loop {
                let timer = cx.background_executor().timer(LOOK);
                match future::select(&mut work, timer).await {
                    Either::Left((done, _)) => {
                        let lost = |_| Err(SshError::Failed("it ended without a reason".into()));
                        break Some(done.unwrap_or_else(lost));
                    }
                    // It ends and cleans up by itself, even if the host is slow to notice.
                    Either::Right(_) if running.is_stopped() => break None,
                    Either::Right(_) => {}
                }
                let text = format!("Downloading {what}… {}", progress(running.progress()));
                let shown = this.update(cx, |this, cx| match notice {
                    // The user may have closed it, which stops nothing.
                    Some(id) => {
                        this.change_notice(id, text, cx);
                        id
                    }
                    None => {
                        let action = NoticeAction::StopDownload(running.clone());
                        this.notify_for_now(Severity::Info, text, action, cx)
                    }
                });
                match shown {
                    Ok(id) => notice = Some(id),
                    // The window is gone.
                    Err(_) => return running.stop(),
                }
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(id) = notice {
                    this.take_notice(id);
                }
                match done {
                    Some(done) if !running.is_stopped() => this.downloaded(&what, &folder, done, cx),
                    _ => {
                        let text = format!("The download of {what} was stopped");
                        this.notify(Severity::Info, text, NoticeAction::None, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn downloaded(
        &mut self,
        what: &str,
        folder: &Path,
        done: Result<Downloaded, SshError>,
        cx: &mut Context<Self>,
    ) {
        let done = match done {
            Ok(done) => done,
            Err(error) => return self.remote_error(&format!("{what} was not downloaded"), &error, cx),
        };
        let mut text = format!("{} was downloaded to {}", name(&done.path), folder.display());
        match done.links {
            0 => {}
            1 => text += ". One link in it was left out",
            links => text += &format!(". {links} links in it were left out"),
        }
        let mut severity = Severity::Info;
        if let Some(problem) = &done.problem {
            severity = Severity::Warning;
            text += &format!(". Some of it may be missing: {problem}");
        }
        self.notify(severity, text, NoticeAction::ShowFile(done.path), cx);
        if self.is_tree_local(cx) {
            let folder = folder.to_owned();
            self.sidebar.tree.update(cx, |tree, cx| tree.note_changed(folder, cx));
        }
    }
}

fn progress((arrived, size): (u64, Option<u64>)) -> String {
    match size {
        Some(size) => format!("{} of {}", amount(arrived), amount(size)),
        None => amount(arrived),
    }
}

fn amount(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} kB", bytes.div_ceil(1000)),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::progress;

    #[test]
    fn progress_is_short() {
        assert_eq!(progress((0, None)), "0 kB");
        assert_eq!(progress((1, Some(2_500_000))), "1 kB of 2.5 MB");
        assert_eq!(progress((1_234_000_000, None)), "1.23 GB");
    }
}
