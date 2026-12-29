//! The bar above a text: the folders that its file is in, and what the cursor is in.

use std::path::{Path, PathBuf};

use gpui::{Context, IntoElement, SharedString, div, prelude::*, px};

use super::Workspace;
use crate::{icons, theme};

/// Folders before a file that is not in the folder that is open.
const FOLDERS: usize = 2;

/// Where a click on a part goes.
#[derive(Clone)]
enum Target {
    Nothing,
    InTree(PathBuf),
    Line(usize),
}

impl Workspace {
    /// The names in the bar, and where they lead.
    fn path_parts(&self, cx: &mut Context<Self>) -> Vec<(SharedString, Target)> {
        let Some(path) = self.current_path() else { return vec![] };
        let mut parts = vec![];
        match self.path_in_folder() {
            Some(inside) => {
                let root = path.ancestors().nth(inside.components().count()).unwrap_or(&path);
                let mut place = root.to_owned();
                for name in inside.components() {
                    place.push(name);
                    let name = name.as_os_str().to_string_lossy().into_owned();
                    parts.push((name.into(), Target::InTree(place.clone())));
                }
            }
            None => {
                let names: Vec<_> = path.components().map(|c| c.as_os_str().to_string_lossy()).collect();
                let from = names.len().saturating_sub(FOLDERS + 1);
                if from > 1 {
                    parts.push(("…".into(), Target::Nothing));
                }
                let names = names[from..].iter();
                parts.extend(names.map(|name| (name.to_string().into(), Target::Nothing)));
            }
        }
        let blocks = self.editor().update(cx, |editor, _| editor.path_of_cursor());
        parts.extend(blocks.into_iter().map(|(line, words)| (words.into(), Target::Line(line))));
        parts
    }

    /// What the bar says, for tests.
    pub fn path_bar(&self, cx: &mut Context<Self>) -> Vec<String> {
        self.path_parts(cx).into_iter().map(|(name, _)| name.to_string()).collect()
    }

    pub(super) fn render_path_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.settings.path_bar || self.is_zen() || self.active_viewer().is_some() {
            return None;
        }
        let path = self.current_path()?;
        let (drawing, color) = icons::of_file(Path::new(&path));
        let parts = self.path_parts(cx);
        let files = parts.iter().take_while(|(_, target)| !matches!(target, Target::Line(_))).count();
        let parts = parts.into_iter().enumerate().map(|(i, (name, target))| {
            let is_file = i + 1 == files;
            let part = div()
                .id(("part", i))
                .flex()
                .items_center()
                .gap_1()
                .min_w(px(24.))
                .px_1()
                .rounded_sm()
                .when(is_file, |part| part.child(icons::icon(drawing, theme::scaled(13.), color)))
                // Folders matter less than what the cursor is in.
                .child(div().min_w_0().max_w(theme::scaled(260.)).truncate().child(name))
                .when(!matches!(target, Target::Nothing), |part| {
                    part.cursor_pointer().hover(|part| part.bg(theme::hover()).text_color(theme::text()))
                })
                .on_click(cx.listener(move |this, _, window, cx| match &target {
                    Target::Nothing => {}
                    Target::InTree(path) => {
                        this.show_tree(window, cx);
                        this.sidebar.tree.update(cx, |tree, cx| tree.reveal(path.clone(), cx));
                    }
                    Target::Line(line) => this.editor().update(cx, |editor, cx| {
                        editor.update(cx, |e| {
                            e.go_to_line(*line, 0);
                            vec![]
                        })
                    }),
                }));
            let arrow = icons::icon(icons::RIGHT, theme::scaled(11.), theme::line_number());
            div()
                .flex()
                .items_center()
                .min_w_0()
                .when(i > 0, |step| step.child(arrow))
                .child(part)
                .into_any_element()
        });
        let parts: Vec<_> = parts.collect();
        Some(
            div()
                .id("path-bar")
                .flex_none()
                .h(theme::scaled(26.))
                .px_2()
                .flex()
                .items_center()
                .overflow_hidden()
                .whitespace_nowrap()
                .bg(theme::background())
                .text_size(theme::scaled(12.5))
                .text_color(theme::muted())
                .children(parts),
        )
    }
}
