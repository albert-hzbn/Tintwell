//! The bar at the bottom.

use editor::Editor;
use gpui::{Context, IntoElement, div, prelude::*, px};

use super::{Place, Workspace, options::ZOOM_STEP};
use crate::{
    commands::*,
    problem::Severity,
    theme::{self},
    viewer::Viewer,
};

/// How much is selected, if anything is.
fn selected(editor: &Editor) -> String {
    let text = editor.snapshot();
    let ranges = editor.selections().iter().map(|s| s.range());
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
fn format(editor: &Editor) -> String {
    let kind = if editor.uses_tabs { "Tabs" } else { "Spaces" };
    let breaks = if editor.line_break() == "\n" { "LF" } else { "CRLF" };
    format!("{kind}: {}   {breaks}", editor.tab_size)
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
        let counts = |n, severity| div().text_color(theme::severity(severity)).child(format!("● {n}"));
        div()
            .flex()
            .flex_none()
            .h(theme::scaled(26.))
            .px_3()
            .gap_4()
            .items_center()
            .bg(theme::panel())
            .border_t_1()
            .border_color(theme::border())
            .text_color(theme::muted())
            .children((errors > 0).then(|| counts(errors, Severity::Error)))
            .children((warnings > 0).then(|| counts(warnings, Severity::Warning)))
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().children(
                message.map(|(severity, text)| div().text_color(theme::severity(severity)).child(text)),
            ))
            .children(self.remote_status().map(|status| {
                div().id("remote").cursor_pointer().text_color(theme::accent()).child(status).on_click(
                    cx.listener(|this, _, window, cx| {
                        if this.connection().is_some() {
                            this.browse_host(&BrowseHost, window, cx);
                        } else {
                            this.choose_host(&ConnectToHost, window, cx);
                        }
                    }),
                )
            }))
            .children(self.preview_offers(cx).into_iter().map(|(label, extension)| {
                let key = gpui::SharedString::from(format!("preview-{extension}"));
                let button = div().id(key).cursor_pointer().text_color(theme::accent()).child(label);
                button.on_click(cx.listener(move |this, _, window, cx| {
                    this.preview_with(Some(&extension), window, cx);
                }))
            }))
            .child(div().id("extensions").cursor_pointer().child(extensions).on_click(
                cx.listener(|this, _, window, cx| this.show_extensions(&ShowExtensions, window, cx)),
            ))
            .child(div().id("language").cursor_pointer().child(kind).on_click(
                cx.listener(|this, _, window, cx| this.change_language(&ChangeLanguage, window, cx)),
            ))
            .children(shown_format)
            .child(place)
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
