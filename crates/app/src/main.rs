use std::{path::PathBuf, process::ExitCode};

use app::{
    file::FileOnDisk,
    workspace::{Workspace, data_folder, development_config},
};
use gpui::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};

const USAGE: &str = "usage: texteditor [FILE] [--extension FOLDER]... [--no-extensions]";

fn main() -> ExitCode {
    let mut path = None;
    let mut folders = vec![];
    let mut use_extensions = true;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--no-extensions") => use_extensions = false,
            Some("--extension") => match args.next() {
                Some(folder) => folders.push(PathBuf::from(folder)),
                None => return fail(USAGE),
            },
            Some(option) if option.starts_with("--") => return fail(USAGE),
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => return fail(USAGE),
        }
    }
    let opened = match path.as_deref().map(FileOnDisk::open).transpose() {
        Ok(opened) => opened,
        Err(error) => {
            let path = path.unwrap_or_default();
            return fail(&format!("cannot open {}: {error}", path.display()));
        }
    };
    let beside_file = opened.as_ref().and_then(|(file, _)| file.path.parent()).map(PathBuf::from);
    let folder = beside_file.or_else(|| std::env::current_dir().ok()).unwrap_or_default();
    let config = match development_config(&folder, &folders) {
        Ok(config) => config.filter(|_| use_extensions),
        Err(error) => return fail(&error),
    };

    gpui_platform::application().run(move |cx: &mut App| {
        app::bind_keys(cx);
        cx.set_menus(app::menu::native_menus());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(1000.), px(700.)), cx);
        let options =
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        let opened = cx.open_window(options, move |window, cx| {
            let workspace = cx.new(|cx| {
                let mut workspace = Workspace::new(opened, folder, window, cx);
                workspace.remember_recent_in(data_folder().join("recent.json"));
                workspace.use_ai_settings(data_folder().join("ai.json"));
                workspace
            });
            // The first frame comes before extensions.
            let editor = workspace.clone();
            window.on_next_frame(move |window, cx| {
                if std::env::var_os("TEXTEDITOR_TRACE").is_some() {
                    eprintln!("frame drawn by: {:?}", window.window_decorations());
                    eprintln!("first frame");
                }
                if let Some(config) = config {
                    editor.update(cx, |w, cx| w.start_extensions(config, cx));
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
