mod assistant;
pub mod commands;
pub mod editor_view;
pub mod file;
mod find;
mod frame;
pub mod menu;
mod panels;
pub mod picker;
mod remote;
pub mod ssh;
pub mod terminal;
pub mod theme;
pub mod unsaved;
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
    unsaved::bind_keys(cx);
    find::bind_keys(cx);
    menu::bind_keys(cx);
    assistant::bind_keys(cx);
}
