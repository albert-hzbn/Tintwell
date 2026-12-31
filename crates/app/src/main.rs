//! Starts the editor with the files or the folder of the command line.

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use app::{
    file::FileOnDisk,
    workspace::{Workspace, data_folder, take_old_data},
};
use extension::Store;
use gpui::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};

const USAGE: &str = "usage: tintwell [FILE or FOLDER]";

fn main() -> ExitCode {
    if let Some(done) = app::hosts::answer_ssh() {
        return done;
    }
    take_old_data();
    let mut path = None;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some(option) if option.starts_with("--") => return fail(USAGE),
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => return fail(USAGE),
        }
    }
    let program = std::env::current_exe().and_then(|exe| exe.canonicalize()).unwrap_or_default();
    // Those that came with the editor are beside its program.
    let store = Store::new(data_folder().join("extensions"), program.with_file_name("extensions"));
    // A single file is only looked at, and does not take the place of what was open before.
    let is_plain_start = path.is_none();
    let shown = path.take_if(|p| p.is_dir());
    let viewed = path.take_if(|p| p.exists() && store.for_file(p).is_some());
    // The window does not wait for a large one.
    let is_large =
        |p: &mut PathBuf| p.metadata().is_ok_and(|data| data.len() > app::editor_view::AT_ONCE as u64);
    let viewed = viewed.or_else(|| path.take_if(is_large));
    let opened = match path.as_deref().map(FileOnDisk::open).transpose() {
        Ok(opened) => opened,
        Err(error) => {
            let path = path.unwrap_or_default();
            return fail(&format!("cannot open {}: {error}", path.display()));
        }
    };
    let file = opened.as_ref().map(|(file, _)| file.path.clone());
    let file = file.or_else(|| viewed.as_ref().and_then(|p| p.canonicalize().ok()));
    let beside_file = file.as_deref().and_then(Path::parent).map(PathBuf::from);
    let folder = shown.clone().and_then(|f| f.canonicalize().ok()).or(beside_file);
    let folder = folder.or_else(|| std::env::current_dir().ok()).unwrap_or_default();

    gpui_platform::application().run(move |cx: &mut App| {
        app::bind_keys(cx);
        app::theme::use_system_font(cx);
        cx.set_menus(app::menu::native_menus());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Desktops find the icon by it.
            app_id: Some("tintwell".into()),
            ..Default::default()
        };
        let opened = cx.open_window(options, move |window, cx| {
            let workspace = cx.new(|cx| {
                let mut workspace = Workspace::new(opened, folder, window, cx);
                workspace.use_settings(data_folder().join("settings.json"), cx);
                workspace.use_shortcuts(data_folder().join("keys.json"), cx);
                workspace.remember_recent_in(data_folder().join("recent.json"));
                workspace.use_ai_settings(data_folder().join("ai.json"));
                workspace.use_hosts(data_folder().join("ssh.json"), program);
                workspace.use_extensions(store, window, cx);
                if is_plain_start || shown.is_some() {
                    let session = data_folder().join("session.json");
                    workspace.use_session(session, is_plain_start, window, cx);
                }
                if let Some(folder) = shown {
                    workspace.open_folder(&folder, window, cx);
                }
                if let Some(file) = viewed {
                    workspace.open_path(&file, window, cx);
                }
                workspace.recover_unsaved(data_folder().join("unsaved"), window, cx);
                workspace
            });
            window.on_next_frame(move |window, _| {
                if std::env::var_os("TINTWELL_TRACE").is_some() {
                    eprintln!("frame drawn by: {:?}", window.window_decorations());
                    eprintln!("first frame");
                }
            });
            workspace
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("cannot open a window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
    ExitCode::SUCCESS
}

fn fail(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::FAILURE
}
