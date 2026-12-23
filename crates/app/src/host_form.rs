//! A form for adding and changing SSH hosts.

use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Render, SharedString, Window,
    actions, div, prelude::*, px, relative,
};

use crate::{
    editor_view::EditorView,
    hosts::Host,
    picker::{field, to_end},
    theme,
};

actions!(host_form, [NextField, PreviousField, Confirm, Press, Dismiss]);

pub fn bind_keys(cx: &mut App) {
    crate::bind(cx, "tab", Box::new(NextField), "HostForm");
    crate::bind(cx, "down", Box::new(NextField), "HostForm");
    crate::bind(cx, "shift-tab", Box::new(PreviousField), "HostForm");
    crate::bind(cx, "up", Box::new(PreviousField), "HostForm");
    crate::bind(cx, "enter", Box::new(Confirm), "HostForm");
    crate::bind(cx, "space", Box::new(Press), "HostButton");
    crate::bind(cx, "escape", Box::new(Dismiss), "HostForm");
}

const FIELDS: [(&str, &str); 8] = [
    ("Name", "What you call it"),
    ("Host", "example.com, an address, or a name from ~/.ssh/config"),
    ("User", "The user who logs in"),
    ("Port", "22"),
    ("Key file", "~/.ssh/id_ed25519"),
    ("Jump host", "me@jump.example.com"),
    ("Folder", "Opened after connecting"),
    ("Password", "Better empty: a key is safer"),
];
const PASSWORD: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HostFormEvent {
    Save,
    SaveAndConnect,
    Delete,
    Cancel,
}

pub struct HostForm {
    /// The name that the host is saved with, if it is.
    pub saved_as: Option<String>,
    title: SharedString,
    note: Option<SharedString>,
    fields: Vec<Entity<EditorView>>,
    buttons: Vec<(HostFormEvent, FocusHandle)>,
    /// Delete was pressed once.
    is_deleting: bool,
    problem: Option<SharedString>,
}

impl EventEmitter<HostFormEvent> for HostForm {}

impl Focusable for HostForm {
    /// The first field that has to be filled in.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.fields[if self.fields[0].read(cx).text().is_empty() { 0 } else { 1 }].focus_handle(cx)
    }
}

impl HostForm {
    pub fn new(
        saved_as: Option<String>,
        host: &Host,
        password: &str,
        note: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let port = host.port.map(|port| port.to_string()).unwrap_or_default();
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        let values = [
            host.name.clone(),
            host.address.clone(),
            text(&host.user),
            port,
            text(&host.identity_file),
            text(&host.proxy_jump),
            text(&host.folder),
            password.to_owned(),
        ];
        let fields = FIELDS.iter().zip(values).enumerate().map(|(index, ((_, hint), value))| {
            let input = cx.new(|cx| {
                let mut input = match index {
                    PASSWORD => EditorView::password(hint, cx),
                    _ => EditorView::single_line(hint, cx),
                };
                input.set_content(&value, cx);
                input
            });
            to_end(&input, cx);
            input
        });
        let fields = fields.collect();
        let title = match &host.name {
            name if name.is_empty() => "Add an SSH host".to_owned(),
            name => format!("Edit {name}"),
        };
        let mut buttons = vec![HostFormEvent::Cancel, HostFormEvent::SaveAndConnect, HostFormEvent::Save];
        if saved_as.is_some() {
            buttons.insert(0, HostFormEvent::Delete);
        }
        HostForm {
            saved_as,
            title: title.into(),
            note: note.map(Into::into),
            fields,
            buttons: buttons.into_iter().map(|event| (event, cx.focus_handle())).collect(),
            is_deleting: false,
            problem: None,
        }
    }

    /// What was typed, and the password.
    pub fn host(&self, cx: &App) -> Result<(Host, String), String> {
        let text = |index: usize| self.fields[index].read(cx).text().trim().to_owned();
        let some = |index: usize| Some(text(index)).filter(|text| !text.is_empty());
        // Someone may type user@host here too.
        let typed = Host::parse(&text(1));
        if typed.address.is_empty() {
            return Err("The host is missing".into());
        }
        let port = match some(3) {
            None => typed.port,
            Some(port) => match port.parse::<u16>() {
                Ok(port) if port > 0 => Some(port),
                _ => return Err("The port must be a number from 1 to 65535".into()),
            },
        };
        let (user, address) = match some(2) {
            Some(user) => (Some(user), typed.address),
            None => (typed.user, typed.address),
        };
        let password = self.fields[PASSWORD].read(cx).text();
        let host = Host {
            name: some(0).unwrap_or_else(|| address.clone()),
            address,
            user,
            port,
            identity_file: some(4),
            proxy_jump: some(5),
            folder: some(6),
            has_password: !password.is_empty(),
        };
        Ok((host, password))
    }

    /// Shows why it cannot be saved.
    pub fn fail(&mut self, problem: String, cx: &mut Context<Self>) {
        self.problem = Some(problem.into());
        cx.notify();
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let fields = self.fields.iter().map(|field| field.focus_handle(cx));
        let all: Vec<_> = fields.chain(self.buttons.iter().map(|(_, focus)| focus.clone())).collect();
        let now = all.iter().position(|focus| focus.is_focused(window)).unwrap_or(0);
        let next = (now + if forward { 1 } else { all.len() - 1 }) % all.len();
        window.focus(&all[next], cx);
        cx.notify();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let button = self.buttons.iter().find(|(_, focus)| focus.is_focused(window));
        self.press(button.map_or(HostFormEvent::Save, |(event, _)| *event), cx);
    }

    fn press(&mut self, event: HostFormEvent, cx: &mut Context<Self>) {
        // Deleting cannot be undone.
        if event == HostFormEvent::Delete && !self.is_deleting {
            self.is_deleting = true;
            cx.notify();
        } else {
            cx.emit(event);
        }
    }

    fn button(
        &self,
        (event, focus): &(HostFormEvent, FocusHandle),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let event = *event;
        let is_main = event == HostFormEvent::Save;
        let label = match event {
            HostFormEvent::Save => "Save",
            HostFormEvent::SaveAndConnect => "Save and Connect",
            HostFormEvent::Delete if self.is_deleting => "Really Delete?",
            HostFormEvent::Delete => "Delete",
            HostFormEvent::Cancel => "Cancel",
        };
        let (color, hover) = match event {
            HostFormEvent::Save => (theme::button(), theme::button_hover()),
            HostFormEvent::Delete => (theme::border(), theme::danger()),
            _ => (theme::border(), theme::hover_strong()),
        };
        div()
            .id(label)
            .key_context("HostButton")
            .track_focus(focus)
            .flex()
            .items_center()
            .h(px(30.))
            .px_3()
            .rounded_md()
            .border_1()
            .border_color(if focus.is_focused(window) { theme::text() } else { color })
            .bg(color)
            .when(is_main, |b| b.text_color(theme::button_text()))
            .hover(move |b| b.bg(hover))
            .cursor_pointer()
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| this.press(event, cx)))
    }
}

impl Render for HostForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = FIELDS.iter().zip(&self.fields).map(|((label, _), input)| {
            let has_focus = input.focus_handle(cx).is_focused(window);
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_none().w(px(76.)).text_color(theme::muted()).child(*label))
                .child(
                    field(input)
                        .flex_1()
                        .min_w_0()
                        .when(has_focus, |field| field.border_color(theme::accent())),
                )
        });
        let rows: Vec<_> = rows.collect();
        let has_password = !self.fields[PASSWORD].read(cx).text().is_empty();
        let warning = "The password is stored as plain text in ssh.json. A key is the better choice.";
        let (left, right): (Vec<_>, Vec<_>) =
            self.buttons.iter().partition(|(event, _)| *event == HostFormEvent::Delete);
        let left: Vec<_> = left.into_iter().map(|button| self.button(button, window, cx)).collect();
        let right: Vec<_> = right.into_iter().map(|button| self.button(button, window, cx)).collect();
        div()
            .key_context("HostForm")
            .occlude()
            .on_action(cx.listener(|this, _: &NextField, window, cx| this.step(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousField, window, cx| this.step(false, window, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| this.confirm(window, cx)))
            .on_action(cx.listener(|this, _: &Press, window, cx| this.confirm(window, cx)))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(HostFormEvent::Cancel)))
            .w(px(520.))
            .max_w(relative(0.94))
            .p_5()
            .flex()
            .flex_col()
            .gap_2()
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border())
            .rounded_lg()
            .shadow_lg()
            .child(
                div()
                    .text_size(px(16.))
                    .line_height(px(22.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .children(self.note.clone().map(|note| div().text_color(theme::muted()).child(note)))
            .children(rows)
            .when(has_password, |form| form.child(div().text_color(theme::muted()).child(warning)))
            .children(self.problem.clone().map(|text| div().text_color(theme::danger()).child(text)))
            .child(
                div()
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(left)
                    .child(div().flex_1())
                    .children(right),
            )
    }
}
