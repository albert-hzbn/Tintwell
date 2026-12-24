//! The settings dialog. What is changed in it counts at once.

use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, IntoElement, Render, ScrollStrategy,
    SharedString, UniformListScrollHandle, Window, actions, div, font, prelude::*, px, relative,
    uniform_list,
};

use crate::{
    settings::Settings,
    theme::{self, Fonts, Theme},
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
    Themes,
    Editor,
    Extensions,
    Files,
}

const SECTIONS: [(Section, &str); 5] = [
    (Section::Fonts, "Fonts"),
    (Section::Themes, "Themes"),
    (Section::Editor, "Editor"),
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
    TextSize,
    WindowSize,
    StandardFonts,
    Font(SharedString),
    Theme(&'static Theme),
    LineNumbers,
    WordWrap,
    StatusBar,
    HiddenFiles,
    TabSize,
    Extension(Listed),
    AddFromFolder,
    Place(Place),
}

/// What is at the right end of a row.
enum Control {
    Number(String),
    Switch(bool),
    Chosen(bool),
    Button(&'static str),
}

pub struct Preferences {
    settings: Settings,
    section: Section,
    rows: Vec<Row>,
    selected: usize,
    extensions: Vec<Listed>,
    /// Those that suit code. Found when they are shown for the first time.
    fonts: Option<Vec<SharedString>>,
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
        let mut view = Preferences {
            settings,
            section: Section::Fonts,
            rows: vec![],
            selected: 0,
            extensions,
            fonts: None,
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

    fn show(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        self.removing = None;
        self.update_rows(cx);
        self.selected = match section {
            Section::Themes => self.rows.iter().position(|row| self.is_chosen(row)).unwrap_or(0),
            _ => 0,
        };
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Nearest);
    }

    fn update_rows(&mut self, cx: &mut Context<Self>) {
        self.rows = match self.section {
            Section::Fonts => {
                let current = SharedString::from(self.settings.fonts.family.clone());
                let mut fonts = self.fonts.get_or_insert_with(|| fonts_for_code(cx)).clone();
                // The chosen one is on top, also if it is not installed.
                fonts.retain(|name| *name != current);
                fonts.insert(0, current);
                let rows = [Row::TextSize, Row::WindowSize, Row::StandardFonts];
                rows.into_iter().chain(fonts.into_iter().map(Row::Font)).collect()
            }
            Section::Themes => theme::all().map(Row::Theme).collect(),
            Section::Editor => {
                vec![Row::LineNumbers, Row::StatusBar, Row::TabSize, Row::HiddenFiles, Row::WordWrap]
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
            Row::Theme(theme) => theme.id == theme::current().id,
            _ => false,
        }
    }

    /// The name of a row, what it is about, and how it is changed.
    fn describe(&self, row: &Row) -> (SharedString, SharedString, Control) {
        let Settings { fonts, line_numbers, word_wrap, status_bar, hidden_files, tab_size } = &self.settings;
        let kind = |theme: &Theme| match (theme.high, theme.light) {
            (true, _) => "high contrast",
            (_, true) => "light",
            _ => "dark",
        };
        match row {
            Row::TextSize => (
                "Text size".into(),
                "for files and terminals".into(),
                Control::Number(fonts.size.to_string()),
            ),
            Row::WindowSize => (
                "Interface size".into(),
                "for menus, tabs and lists".into(),
                Control::Number(fonts.window_size.to_string()),
            ),
            Row::StandardFonts => ("Standard font and sizes".into(), "".into(), Control::Button("Use")),
            Row::Font(name) => (name.clone(), "".into(), Control::Chosen(self.is_chosen(row))),
            Row::Theme(theme) => {
                (theme.label.into(), kind(theme).into(), Control::Chosen(self.is_chosen(row)))
            }
            Row::LineNumbers => ("Line numbers".into(), "".into(), Control::Switch(*line_numbers)),
            Row::WordWrap => {
                ("Word wrap".into(), "long lines go on in the next row".into(), Control::Switch(*word_wrap))
            }
            Row::StatusBar => ("Status bar".into(), "".into(), Control::Switch(*status_bar)),
            Row::HiddenFiles => (
                "Hidden files".into(),
                "in the file tree, with names like .env".into(),
                Control::Switch(*hidden_files),
            ),
            Row::TabSize => (
                "Tab size".into(),
                "in spaces, also for indenting".into(),
                Control::Number(tab_size.to_string()),
            ),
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
            Row::Place(place) => {
                let (name, about) = match place {
                    Place::Hosts => ("SSH hosts", "all connections, in ssh.json"),
                    Place::Ai => ("AI models", "servers and models, in ai.json"),
                    Place::Shortcuts => ("Keyboard shortcuts", "a list of all commands"),
                    Place::SettingsFile => ("These settings as a file", "settings.json"),
                };
                (name.into(), about.into(), Control::Button("Open"))
            }
        }
    }

    /// Presses the button of a row, chooses it or turns it on or off.
    fn confirm(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).cloned() else { return };
        self.selected = index;
        match row {
            Row::TextSize | Row::WindowSize | Row::TabSize => {}
            Row::StandardFonts => self.settings.fonts = Fonts::default(),
            Row::Font(name) => self.settings.fonts.family = name.to_string(),
            Row::Theme(theme) => return cx.emit(PreferencesEvent::ThemeChosen(theme)),
            Row::LineNumbers => self.settings.line_numbers ^= true,
            Row::WordWrap => self.settings.word_wrap ^= true,
            Row::StatusBar => self.settings.status_bar ^= true,
            Row::HiddenFiles => self.settings.hidden_files ^= true,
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
            Row::TextSize => settings.fonts.size += by,
            Row::WindowSize => settings.fonts.window_size += by,
            Row::TabSize => settings.tab_size = settings.tab_size.saturating_add_signed(by as isize),
            Row::LineNumbers => settings.line_numbers = by > 0.,
            Row::WordWrap => settings.word_wrap = by > 0.,
            Row::StatusBar => settings.status_bar = by > 0.,
            Row::HiddenFiles => settings.hidden_files = by > 0.,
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
            Control::Chosen(chosen) => div().text_color(theme::accent()).when(chosen, |c| c.child("✓")),
            Control::Button(label) => div().child(button("press", label.into())),
        };
        let family = match row {
            Row::Font(name) => Some(name.clone()),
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

/// The fonts in which all letters have the same width.
fn fonts_for_code(cx: &App) -> Vec<SharedString> {
    let system = cx.text_system();
    let mut names = system.all_font_names();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    let replacement = system.resolve_font(&font("no such font"));
    let suits = |name: &String| {
        // Names that start with a dot are the system's own.
        if name.starts_with('.') {
            return false;
        }
        let id = system.resolve_font(&font(name.clone()));
        // One that cannot be loaded is replaced by another.
        if id == replacement && name != theme::FONT {
            return false;
        }
        let width = |letter| system.advance(id, px(100.), letter).map(|size| f32::from(size.width));
        matches!((width('i'), width('W')), (Ok(i), Ok(w)) if i > 0. && (i - w).abs() < 0.5)
    };
    names.into_iter().filter(suits).map(SharedString::from).collect()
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
                            .w(theme::scaled(180.))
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
