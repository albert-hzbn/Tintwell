//! The settings dialog. What is changed in it counts at once.

mod fonts;
mod rows;

use fonts::Installed;
use rows::{Choice, HELP, LOOKS, Number, Switch, WINDOW};

use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, IntoElement, Render, ScrollStrategy,
    SharedString, Task, UniformListScrollHandle, Window, actions, div, font, prelude::*, px, relative, rgba,
    uniform_list,
};
use syntax::Kind;

use crate::{
    settings::Settings,
    theme::{self, Theme},
};

actions!(preferences, [Next, Previous, NextSection, PreviousSection, More, Less, Confirm, Dismiss]);

const CONTEXT: &str = "Settings";

pub fn bind_keys(cx: &mut App) {
    for (keys, action) in [
        ("down", Box::new(Next) as Box<dyn gpui::Action>),
        ("up", Box::new(Previous)),
        ("tab", Box::new(NextSection)),
        ("shift-tab", Box::new(PreviousSection)),
        ("right", Box::new(More)),
        ("left", Box::new(Less)),
        ("enter", Box::new(Confirm)),
        ("space", Box::new(Confirm)),
        ("escape", Box::new(Dismiss)),
    ] {
        crate::bind(cx, keys, action, CONTEXT);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Fonts,
    WindowFont,
    Themes,
    Window,
    Editor,
    Typing,
    Extensions,
    Files,
}

const SECTIONS: [(Section, &str); 8] = [
    (Section::Fonts, "Fonts and sizes"),
    (Section::WindowFont, "Interface font"),
    (Section::Themes, "Themes"),
    (Section::Window, "Window"),
    (Section::Editor, "Editor"),
    (Section::Typing, "Typing and saving"),
    (Section::Extensions, "Extensions"),
    (Section::Files, "Connections and more"),
];

/// An extension as the dialog shows it.
#[derive(Clone)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub about: String,
    pub is_added: bool,
    pub has_update: bool,
    /// Whether it can be added again after it was removed.
    pub is_shipped: bool,
}

/// Places where other things are changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Hosts,
    Ai,
    Shortcuts,
    SettingsFile,
}

#[derive(Clone)]
pub enum PreferencesEvent {
    Changed(Settings),
    ThemeChosen(&'static Theme),
    Add(String),
    AddFromFolder,
    Remove(String),
    Show(Place),
    Close,
}

#[derive(Clone)]
enum Row {
    Number(Number),
    Choice(Choice),
    Switch(&'static Switch),
    StandardFonts,
    Font(SharedString),
    /// For everything around the text. Without a name, it is that of the system.
    WindowFont(SharedString),
    Theme(&'static Theme),
    Extension(Listed),
    AddFromFolder,
    Place(Place),
}

/// What is at the right end of a row.
enum Control {
    Number(String),
    Switch(bool),
    Chosen(bool),
    Theme(&'static Theme, bool),
    Button(&'static str),
}

pub struct Preferences {
    settings: Settings,
    section: Section,
    rows: Vec<Row>,
    selected: usize,
    extensions: Vec<Listed>,
    /// Empty until all fonts were looked at.
    installed: Installed,
    _search: Task<()>,
    /// An extension that is gone for good if its button is pressed once more.
    removing: Option<String>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<PreferencesEvent> for Preferences {}

impl Focusable for Preferences {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Preferences {
    pub fn new(settings: Settings, extensions: Vec<Listed>, cx: &mut Context<Self>) -> Self {
        let system = cx.text_system().clone();
        let search = cx.background_spawn(async move { fonts::find(&system) });
        let search = cx.spawn(async move |this, cx| {
            let installed = search.await;
            let _ = this.update(cx, |this: &mut Self, cx| this.show_installed(installed, cx));
        });
        let mut view = Preferences {
            settings,
            section: Section::Fonts,
            rows: vec![],
            selected: 0,
            extensions,
            installed: Installed::default(),
            _search: search,
            removing: None,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        view.show(Section::Fonts, cx);
        view
    }

    pub fn section(&self) -> Section {
        self.section
    }

    /// What the rows say, for tests.
    pub fn labels(&self) -> Vec<String> {
        self.rows.iter().map(|row| self.describe(row).0.to_string()).collect()
    }

    pub fn set_extensions(&mut self, extensions: Vec<Listed>, cx: &mut Context<Self>) {
        self.extensions = extensions;
        if self.section == Section::Extensions {
            self.update_rows(cx);
        }
    }

    /// Fills the lists of fonts. The same row stays selected.
    fn show_installed(&mut self, installed: Installed, cx: &mut Context<Self>) {
        self.installed = installed;
        if !matches!(self.section, Section::Fonts | Section::WindowFont) {
            return;
        }
        let label = |this: &Self, row: &Row| this.describe(row).0;
        let selected = self.rows.get(self.selected).map(|row| label(self, row));
        self.update_rows(cx);
        let again = self.rows.iter().position(|row| Some(label(self, row)) == selected);
        self.selected = again.unwrap_or(0);
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Nearest);
    }

    fn show(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        self.removing = None;
        self.update_rows(cx);
        self.selected = match section {
            Section::Themes | Section::WindowFont => {
                self.rows.iter().position(|row| self.is_chosen(row)).unwrap_or(0)
            }
            _ => 0,
        };
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Nearest);
    }

    fn update_rows(&mut self, cx: &mut Context<Self>) {
        self.rows = match self.section {
            Section::Fonts => {
                let current = SharedString::from(self.settings.fonts.family.clone());
                let mut fonts = self.installed.for_code.clone();
                // The chosen one is on top, also if it is not installed.
                fonts.retain(|name| *name != current);
                fonts.insert(0, current);
                let sizes = [Number::TextSize, Number::WindowSize, Number::LineHeight].map(Row::Number);
                let rows = sizes.into_iter().chain([Row::StandardFonts]);
                rows.chain(fonts.into_iter().map(Row::Font)).collect()
            }
            Section::WindowFont => {
                let current = SharedString::from(self.settings.fonts.window_family.clone());
                let mut fonts = self.installed.with_letters.clone();
                if !current.is_empty() && !fonts.contains(&current) {
                    fonts.insert(0, current);
                }
                [SharedString::default()].into_iter().chain(fonts).map(Row::WindowFont).collect()
            }
            Section::Themes => theme::all().map(Row::Theme).collect(),
            Section::Window => WINDOW.iter().map(Row::Switch).collect(),
            Section::Editor => {
                let rest =
                    [Row::Number(Number::Margin), Row::Number(Number::Ruler), Row::Choice(Choice::Cursor)];
                LOOKS.iter().map(Row::Switch).chain(rest).collect()
            }
            Section::Typing => {
                let first = [Row::Choice(Choice::AutoSave), Row::Number(Number::TabSize)];
                first.into_iter().chain(HELP.iter().map(Row::Switch)).collect()
            }
            Section::Extensions => {
                let extensions = self.extensions.iter().cloned().map(Row::Extension);
                extensions.chain([Row::AddFromFolder]).collect()
            }
            Section::Files => {
                [Place::Hosts, Place::Ai, Place::Shortcuts, Place::SettingsFile].map(Row::Place).into()
            }
        };
        self.selected = self.selected.min(self.rows.len() - 1);
        cx.notify();
    }

    fn step_section(&mut self, by: usize, cx: &mut Context<Self>) {
        let at = SECTIONS.iter().position(|(section, _)| *section == self.section).unwrap_or(0);
        self.show(SECTIONS[(at + by) % SECTIONS.len()].0, cx);
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        self.removing = None;
        self.selected = self.selected.saturating_add_signed(by).min(self.rows.len() - 1);
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn is_chosen(&self, row: &Row) -> bool {
        match row {
            Row::Font(name) => *name == self.settings.fonts.family,
            Row::WindowFont(name) => *name == self.settings.fonts.window_family,
            Row::Theme(theme) => theme.id == theme::current().id,
            _ => false,
        }
    }

    /// The name of a row, what it is about, and how it is changed.
    fn describe(&self, row: &Row) -> (SharedString, SharedString, Control) {
        let kind = |theme: &Theme| match (theme.high, theme.light) {
            (true, _) => "high contrast",
            (_, true) => "light",
            _ => "dark",
        };
        match row {
            Row::Number(number) => number.describe(&self.settings),
            Row::Choice(choice) => choice.describe(&self.settings),
            Row::Switch(switch) => {
                let on = *(switch.of)(&mut self.settings.clone());
                (switch.name.into(), switch.about.into(), Control::Switch(on))
            }
            Row::StandardFonts => ("Standard font and sizes".into(), "".into(), Control::Button("Use")),
            Row::Font(name) => (name.clone(), "".into(), Control::Chosen(self.is_chosen(row))),
            Row::WindowFont(name) if name.is_empty() => {
                ("That of the system".into(), "".into(), Control::Chosen(self.is_chosen(row)))
            }
            Row::WindowFont(name) => (name.clone(), "".into(), Control::Chosen(self.is_chosen(row))),
            Row::Theme(theme) => {
                (theme.label.into(), kind(theme).into(), Control::Theme(theme, self.is_chosen(row)))
            }
            Row::Extension(listed) => {
                let button = match listed {
                    Listed { is_added: false, .. } => "Add",
                    Listed { has_update: true, .. } => "Update",
                    _ if self.removing.as_ref() == Some(&listed.id) => "Really remove?",
                    _ => "Remove",
                };
                (listed.name.clone().into(), listed.about.clone().into(), Control::Button(button))
            }
            Row::AddFromFolder => (
                "Add from a folder…".into(),
                "it can do whatever you can, so trust its source".into(),
                Control::Button("Choose"),
            ),
            Row::Place(place) => rows::describe_place(*place),
        }
    }

    /// Presses the button of a row, chooses it or turns it on or off.
    fn confirm(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).cloned() else { return };
        self.selected = index;
        match row {
            Row::Number(_) => {}
            Row::Choice(choice) => choice.adjust(1, &mut self.settings),
            Row::Switch(switch) => *(switch.of)(&mut self.settings) ^= true,
            Row::StandardFonts => rows::use_standard_fonts(&mut self.settings),
            Row::Font(name) => self.settings.fonts.family = name.to_string(),
            Row::WindowFont(name) => self.settings.fonts.window_family = name.to_string(),
            Row::Theme(theme) => return cx.emit(PreferencesEvent::ThemeChosen(theme)),
            Row::Extension(listed) => return self.press_extension(listed, cx),
            Row::AddFromFolder => return cx.emit(PreferencesEvent::AddFromFolder),
            Row::Place(place) => return cx.emit(PreferencesEvent::Show(place)),
        }
        self.changed(cx);
    }

    fn press_extension(&mut self, listed: Listed, cx: &mut Context<Self>) {
        let was_asked = self.removing.take().is_some_and(|id| id == listed.id);
        if !listed.is_added || listed.has_update {
            cx.emit(PreferencesEvent::Add(listed.id));
        } else if listed.is_shipped || was_asked {
            cx.emit(PreferencesEvent::Remove(listed.id));
        } else {
            self.removing = Some(listed.id);
        }
        cx.notify();
    }

    /// Changes a number, or turns something on or off.
    fn adjust(&mut self, index: usize, by: f32, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index) else { return };
        let settings = &mut self.settings;
        match row {
            Row::Number(number) => number.adjust(by, settings),
            Row::Choice(choice) => choice.adjust(by as isize, settings),
            Row::Switch(switch) => *(switch.of)(settings) = by > 0.,
            _ => return,
        }
        self.selected = index;
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.settings.keep_in_range();
        cx.emit(PreferencesEvent::Changed(self.settings.clone()));
        cx.notify();
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.rows[index];
        let (name, about, control) = self.describe(row);
        let button = |id: &'static str, label: SharedString| {
            div()
                .id((id, index))
                .flex_none()
                .px_2()
                .rounded_sm()
                .bg(theme::border())
                .hover(|b| b.bg(theme::hover_strong()))
                .cursor_pointer()
                .child(label)
        };
        let control = match control {
            Control::Number(number) => div()
                .flex()
                .items_center()
                .gap_1()
                .child(button("less", "−".into()).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.adjust(index, -1., cx);
                })))
                .child(div().w(theme::scaled(32.)).text_center().child(number))
                .child(button("more", "+".into()).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.adjust(index, 1., cx);
                }))),
            Control::Switch(on) => {
                let knob = div().size(px(12.)).rounded_full().bg(theme::button_text());
                let track = div().w(px(30.)).h(px(16.)).p(px(2.)).rounded_full().flex();
                match on {
                    true => track.bg(theme::button()).justify_end().child(knob),
                    false => track.bg(theme::muted()).child(knob),
                }
            }
            Control::Chosen(chosen) => check(chosen),
            Control::Theme(theme, chosen) => {
                div().flex().items_center().gap_2().child(check(chosen)).child(sample(theme))
            }
            Control::Button(label) => div().child(button("press", label.into())),
        };
        let family = match row {
            Row::Font(name) => Some(name.clone()),
            Row::WindowFont(name) if !name.is_empty() => Some(name.clone()),
            _ => None,
        };
        div()
            .id(index)
            .h(theme::scaled(32.))
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded_sm()
            .cursor_pointer()
            .hover(|row| row.bg(theme::hover()))
            .when(index == self.selected, |row| row.bg(theme::selection()))
            .child(div().flex_none().when_some(family, |name, family| name.font(font(family))).child(name))
            .child(div().flex_1().min_w_0().truncate().text_color(theme::muted()).child(about))
            .child(control.flex_none())
            .on_click(cx.listener(move |this, _, _, cx| this.confirm(index, cx)))
            .into_any_element()
    }

    fn render_section(
        &self,
        section: Section,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id(name)
            .h(theme::scaled(30.))
            .px_3()
            .flex()
            .items_center()
            .rounded_sm()
            .cursor_pointer()
            .hover(|row| row.bg(theme::hover()))
            .when(section == self.section, |row| row.bg(theme::hover_strong()))
            .child(name)
            .on_click(cx.listener(move |this, _, _, cx| this.show(section, cx)))
    }
}

fn check(chosen: bool) -> gpui::Div {
    div().text_color(theme::accent()).when(chosen, |check| check.child("✓"))
}

/// A theme in small: words in its colors, on its ground.
fn sample(theme: &'static Theme) -> gpui::Div {
    let words = [Kind::Keyword, Kind::Function, Kind::String, Kind::Number, Kind::Comment];
    let word = |(kind, width): (Kind, f32)| {
        div().w(px(width)).h(px(4.)).rounded_full().bg(rgba(theme.syntax[kind as usize].color))
    };
    div()
        .h(px(20.))
        .px_2()
        .flex()
        .items_center()
        .gap_1()
        .rounded_md()
        .border_1()
        .border_color(theme::border())
        .bg(rgba(theme.background))
        .children(words.into_iter().zip([14., 20., 16., 8., 22.]).map(word))
}

impl Render for Preferences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
            let range = range.start..range.end.min(this.rows.len());
            range.map(|index| this.render_row(index, cx)).collect::<Vec<_>>()
        });
        let sections = SECTIONS.map(|(section, name)| self.render_section(section, name, cx));
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .occlude()
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &NextSection, _, cx| this.step_section(1, cx)))
            .on_action(
                cx.listener(|this, _: &PreviousSection, _, cx| this.step_section(SECTIONS.len() - 1, cx)),
            )
            .on_action(cx.listener(|this, _: &More, _, cx| this.adjust(this.selected, 1., cx)))
            .on_action(cx.listener(|this, _: &Less, _, cx| this.adjust(this.selected, -1., cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| this.confirm(this.selected, cx)))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(PreferencesEvent::Close)))
            .w(px(760.))
            .max_w(relative(0.94))
            .h(px(500.))
            .max_h(relative(0.9))
            .flex()
            .flex_col()
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border())
            .rounded_lg()
            .shadow_lg()
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_2()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(theme::border())
                    .child(div().flex_1().font_weight(gpui::FontWeight::SEMIBOLD).child("Settings"))
                    .child(
                        div()
                            .id("close")
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|b| b.bg(theme::hover_strong()))
                            .child(crate::icons::close_icon())
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PreferencesEvent::Close))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .flex_none()
                            .w(theme::scaled(215.))
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .border_r_1()
                            .border_color(theme::border())
                            .children(sections),
                    )
                    .child(
                        div().flex_1().min_w_0().p_2().flex().flex_col().child(
                            uniform_list("rows", self.rows.len(), rows)
                                .track_scroll(&self.scroll)
                                .flex_1()
                                .min_h_0(),
                        ),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_1()
                    .border_t_1()
                    .border_color(theme::border())
                    .text_color(theme::muted())
                    .child("↑ ↓ select   ← → change   Enter choose   Tab next section   Esc close"),
            )
    }
}
