mod assistant;
pub mod commands;
pub mod editor_view;
mod extensions;
pub mod file;
mod find;
mod folder;
pub mod form;
mod form_files;
mod frame;
pub mod hosts;
mod icons;
pub mod kernel;
pub mod menu;
pub mod notebook;
mod panels;
pub mod picker;
pub mod preferences;
pub mod problem;
mod remote;
mod session;
mod settings;
mod split;
pub mod ssh;
mod start;
pub mod terminal;
pub mod theme;
mod themes;
pub mod tree;
pub mod unsaved;
pub mod viewer;
pub mod workspace;

/// Binds a key within a part of the window. `secondary` means Cmd on macOS and Ctrl elsewhere.
fn bind(cx: &mut gpui::App, keys: &str, action: Box<dyn gpui::Action>, context: &str) {
    let context = gpui::KeyBindingContextPredicate::parse(context).expect("a valid context");
    let binding = gpui::KeyBinding::load(keys, action, Some(context.into()), false, None, cx);
    cx.bind_keys([binding.expect("a valid key")]);
}

pub fn bind_keys(cx: &mut gpui::App) {
    editor_view::bind_keys(cx);
    commands::bind_keys(cx);
    picker::bind_keys(cx);
    tree::bind_keys(cx);
    unsaved::bind_keys(cx);
    preferences::bind_keys(cx);
    viewer::bind_keys(cx);
    form::bind_keys(cx);
    notebook::bind_keys(cx);
    find::bind_keys(cx);
    menu::bind_keys(cx);
    assistant::bind_keys(cx);
}
