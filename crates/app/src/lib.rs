//! The window: everything that can be seen, and what connects it to files, hosts and programs.

pub mod clipboard;
pub mod commands;
pub(crate) mod context_menus;
pub mod editor_view;
pub mod file;
pub mod form;
pub mod hosts;
mod icons;
pub mod kernel;
pub mod menu;
pub mod notebook;
pub mod picker;
pub mod preferences;
pub mod problem;
pub mod search;
pub mod search_panel;
mod settings;
pub mod ssh;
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
    workspace::find::bind_keys(cx);
    search_panel::bind_keys(cx);
    menu::bind_keys(cx);
    workspace::assistant::bind_keys(cx);
}
