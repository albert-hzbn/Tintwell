//! The bar at the bottom.

use editor::Editor;
use gpui::{Action, Context, Div, ElementId, IntoElement, Stateful, Window, div, prelude::*, px};

use super::{Place, Workspace, options::ZOOM_STEP};
use crate::{
    commands::*,
    icons,
    problem::Severity,
    theme::{self},
    viewer::Viewer,
};

/// How much is selected, if anything is.
fn selected(editor: &Editor) -> String {
    let text = editor.snapshot();
    let ranges = editor.selections().iter().map(|s| s.range()).filter(|r| !r.is_empty());
    let letters: usize =
        ranges.map(|r| text.rope().byte_to_char(r.end) - text.rope().byte_to_char(r.start)).sum();
    match (editor.selections().len(), letters) {
        (1, 0) => String::new(),
        (1, letters) => format!(" ({letters} selected)"),
        (cursors, 0) => format!(" ({cursors} cursors)"),
        (cursors, letters) => format!(" ({cursors} cursors, {letters} selected)"),
    }
}

/// How the text is indented, and how its lines end.
fn format(editor: &Editor) -> [String; 2] {
    let kind = if editor.uses_tabs { "Tabs" } else { "Spaces" };
    let breaks = if editor.line_break() == "\n" { "LF" } else { "CRLF" };
    [format!("{kind}: {}", editor.tab_size), breaks.to_owned()]
}

/// Something in the bar that can be clicked.
fn item(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h_full()
        .px_2()
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .hover(|item| item.bg(theme::hover()).text_color(theme::text()))
}

impl Workspace {
    pub(super) fn status(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (position, selected, format, errors, warnings, message) = self.editor().update(cx, |e, _| {
            (
                e.editor().position(),
                selected(e.editor()),
                format(e.editor()),
                e.count(Severity::Error),
                e.count(Severity::Warning),
                e.message_at_cursor(),
            )
        });
        let is_slow = self.editor().read(cx).is_slow();
        let mut shown_format = None;
        let (kind, place) = match (&self.tab().file, self.active_viewer()) {
            (Place::Viewed(viewed), Some(viewer)) => {
                let viewer = viewer.read(cx);
                let place = if viewer.is_shown() { viewer.place() } else { String::new() };
                (viewed.extension_name.clone(), place)
            }
            (_, Some(viewer)) if viewer.read(cx).notebook().is_some() => {
                (self.helper_name().unwrap_or_default(), viewer.read(cx).place())
            }
            _ => {
                let place = format!("Ln {}, Col {}{selected}", position.line + 1, position.column + 1);
                shown_format = Some(format);
                (self.tab().language.to_owned(), place)
            }
        };
        let extensions = match self.extensions.count {
            0 => "Extensions".to_owned(),
            count => format!("Extensions: {count}"),
        };
        let counts = |id: &'static str, n: usize, severity, cx: &mut Context<Self>| {
            let dot = div().size(px(7.)).rounded_full().bg(theme::severity(severity));
            let problems = item(id).child(dot).child(n.to_string());
            let next =
                |this: &mut Self, _: &gpui::ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                    this.run(Box::new(NextProblem), window, cx)
                };
            (n > 0).then(|| problems.on_click(cx.listener(next)))
        };
        // What most of the items do is a command too.
        let run = |id: &'static str, label: String, action: Box<dyn Action>, cx: &mut Context<Self>| {
            item(id)
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| this.run(action.boxed_clone(), window, cx)))
        };
        let formats = shown_format.map(|[indentation, breaks]| {
            [
                run("indentation", indentation, Box::new(ChangeIndentation), cx),
                run("line-breaks", breaks, Box::new(SwitchLineBreaks), cx),
            ]
        });
        let has_lines = self.is_enabled(&GoToLine, cx);
        let place = match has_lines {
            true => run("place", place, Box::new(GoToLine), cx),
            false => item("place").cursor_default().child(place),
        };
        let remote = self.remote_status().map(|status| {
            item("remote").text_color(theme::accent()).child(status).on_click(cx.listener(
                |this, _, window, cx| {
                    if this.connection().is_some() {
                        this.browse_host(&BrowseHost, window, cx);
                    } else {
                        this.choose_host(&ConnectToHost, window, cx);
                    }
                },
            ))
        });
        let branch = self.git_status().map(|status| {
            item("branch")
                .child(icons::icon(icons::BRANCH, theme::scaled(13.), theme::muted()))
                .child(status)
                .on_click(cx.listener(|this, _, window, cx| this.run(Box::new(ChangedFiles), window, cx)))
        });
        let previews = self.preview_offers(cx).into_iter().map(|(label, extension)| {
            let key = gpui::SharedString::from(format!("preview-{extension}"));
            item(key).text_color(theme::accent()).child(label).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.preview_with(Some(&extension), window, cx);
                },
            ))
        });
        let previews: Vec<_> = previews.collect();
        div()
            .flex()
            .flex_none()
            .h(theme::scaled(26.))
            .px_1()
            .items_center()
            .bg(theme::panel())
            .border_t_1()
            .border_color(theme::border())
            .text_size(theme::scaled(12.5))
            .text_color(theme::muted())
            .children(remote)
            .children(branch)
            .when(is_slow, |bar| bar.child(item("working").cursor_default().child("Working…")))
            .children(counts("errors", errors, Severity::Error, cx))
            .children(counts("warnings", warnings, Severity::Warning, cx))
            .child(div().flex_1().min_w_0().px_2().overflow_hidden().whitespace_nowrap().children(
                message.map(|(severity, text)| div().text_color(theme::severity(severity)).child(text)),
            ))
            .children(previews)
            .child(place)
            .children(formats.into_iter().flatten())
            .child(run("language", kind, Box::new(ChangeLanguage), cx))
            .child(run("extensions", extensions, Box::new(ShowExtensions), cx))
            .children(self.render_zoom(cx))
    }

    /// Buttons that make what an extension shows smaller and larger.
    fn render_zoom(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let viewer = self
            .active_viewer()
            .filter(|viewer| viewer.read(cx).is_shown() && !viewer.read(cx).is_program())?;
        let percent = viewer.read(cx).percent();
        let button = |id: &'static str, label: String, change: fn(&mut Viewer, &mut Context<Viewer>)| {
            let viewer = viewer.clone();
            let button = div().id(id).px_1().rounded_sm().cursor_pointer().hover(|d| d.bg(theme::hover()));
            button.child(label).on_click(move |_, _, cx| viewer.update(cx, change))
        };
        Some(
            div()
                .flex()
                .flex_none()
                .child(button("smaller", "−".into(), |v, cx| v.zoom_by(1. / ZOOM_STEP as f64, cx)))
                .child(
                    button("fit", format!("{percent}%"), |v, cx| v.reset_zoom(cx)).w(px(48.)).text_center(),
                )
                .child(button("larger", "+".into(), |v, cx| v.zoom_by(ZOOM_STEP as f64, cx))),
        )
    }
}
