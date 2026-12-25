//! Taking over what the extension says about the cells.

use std::sync::Arc;

use base64::Engine;
use extension::notebook::{Act, Block, Cell, Notebook, Output, Picture, Shown};
use gpui::{
    App, Context, Entity, Focusable, Image, ImageFormat, ListOffset, Subscription, Window, prelude::*, px,
};

use super::{NotebookEvent, NotebookView, drawing::language_of};
use crate::{
    editor_view::{EditorEvent, EditorView},
    file::LANGUAGES,
    workspace::form_files::difference,
};

pub(super) struct CellView {
    pub(super) cell: Cell,
    pub(super) editor: Entity<EditorView>,
    pub(super) outputs: Vec<(u64, OutputView)>,
    /// How words look.
    pub(super) words: Vec<Drawn>,
    /// Whether words show how they are written.
    pub(super) is_open: bool,
    /// Whether long outputs show everything.
    pub(super) is_long: bool,
    _changes: Subscription,
}

pub(super) enum OutputView {
    Text(Entity<EditorView>, bool),
    Blocks(Vec<Drawn>),
}

/// A block that is ready to be drawn.
pub(super) enum Drawn {
    Block(Block),
    Picture(Arc<Image>, f32, f32),
    /// It cannot be read.
    Broken,
}

pub(super) fn drawn(blocks: Vec<Block>) -> Vec<Drawn> {
    let ready = |block| match block {
        Block::Picture(picture) => load(&picture)
            .map_or(Drawn::Broken, |image| Drawn::Picture(Arc::new(image), picture.width, picture.height)),
        block => Drawn::Block(block),
    };
    blocks.into_iter().map(ready).collect()
}

fn load(picture: &Picture) -> Option<Image> {
    let format = match picture.format.as_str() {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "svg" => ImageFormat::Svg,
        _ => return None,
    };
    let data = base64::engine::general_purpose::STANDARD.decode(&picture.data).ok()?;
    Some(Image::from_bytes(format, data))
}

impl NotebookView {
    /// Shows what the extension has answered. Its text is in the file already.
    pub fn show(&mut self, mut book: Notebook, window: &mut Window, cx: &mut Context<Self>) {
        self.is_asked = false;
        let changed = std::mem::take(&mut book.changed);
        let (order, chosen) = (book.order.clone(), book.chosen);
        if book.stop {
            self.kernel = None;
        }
        if let Some(start) = book.start.take() {
            cx.emit(NotebookEvent::Start(start));
        }
        if let Some((kernel, _)) = &self.kernel {
            book.say.drain(..).for_each(|line| kernel.say(line));
        }
        let language = LANGUAGES.iter().find(|name| **name == book.language).copied().unwrap_or("plaintext");
        self.about = book;

        let was_typing = self.typed_in(window, cx).is_some();
        let mut before: Vec<Option<CellView>> = self.cells.drain(..).map(Some).collect();
        let old: Vec<u64> = before.iter().flatten().map(|view| view.cell.id).collect();
        let mut changed: Vec<Option<Cell>> = changed.into_iter().map(Some).collect();
        for id in &order {
            let new = changed.iter_mut().find(|cell| cell.as_ref().is_some_and(|cell| cell.id == *id));
            let new = new.and_then(Option::take);
            let view = before.iter_mut().find(|view| view.as_ref().is_some_and(|view| view.cell.id == *id));
            let view = match (view.and_then(Option::take), new) {
                (Some(view), Some(cell)) => self.changed_view(view, cell, language, cx),
                (Some(view), None) => view,
                (None, Some(cell)) => self.new_view(cell, language, window, cx),
                (None, None) => continue,
            };
            self.cells.push(view);
        }
        let new: Vec<u64> = self.cells.iter().map(|view| view.cell.id).collect();
        // The rest of the list stays where it is.
        let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let most = old.len().min(new.len()) - start;
        let end = old.iter().rev().zip(new.iter().rev()).take(most).take_while(|(a, b)| a == b).count();
        if old != new {
            let focuses =
                self.cells[start..new.len() - end].iter().map(|view| Some(view.editor.focus_handle(cx)));
            let focuses: Vec<_> = focuses.collect();
            self.list.splice_focusable(start..old.len() - end, focuses);
            if old.is_empty() {
                // It would be at the end now.
                self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
            }
        }
        if let Some(chosen) = chosen.filter(|chosen| self.index(*chosen).is_some()) {
            self.choose(chosen, cx);
            self.is_adding = false;
            if std::mem::take(&mut self.wants_typing) {
                self.type_in(chosen, window, cx);
            }
        }
        if self.chosen.is_none_or(|chosen| self.index(chosen).is_none()) {
            self.chosen = self.cells.first().map(|view| view.cell.id);
        }
        // The cell that was typed in may be gone.
        if was_typing && self.typed_in(window, cx).is_none() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
        self.go_on(cx);
    }

    fn editor_for(&self, text: &str, language: &'static str, cx: &mut Context<Self>) -> Entity<EditorView> {
        let (zoom, word_wrap, typing) = (self.zoom, self.word_wrap, self.typing);
        cx.new(|cx| {
            let mut view = EditorView::new(editor::Editor::new(text::Buffer::new(text)), cx);
            view.is_cell = true;
            view.line_numbers = false;
            view.word_wrap = word_wrap;
            view.set_typing(typing.0, typing.1);
            view.set_language(language, cx);
            view.set_zoom(zoom, cx);
            view
        })
    }

    fn new_view(
        &mut self,
        cell: Cell,
        language: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CellView {
        let id = cell.id;
        let editor = self.editor_for(&cell.text, language_of(&cell, language), cx);
        let changes = cx.subscribe_in(&editor, window, move |this, editor, event, window, cx| match event {
            EditorEvent::Changed(..) => {
                let text = editor.read(cx).text();
                let Some(index) = this.index(id) else { return };
                let cell = &mut this.cells[index].cell;
                if cell.text != text {
                    cell.text.clone_from(&text);
                    this.act(Act::Write { cell: id, text }, cx);
                }
                cx.notify();
            }
            EditorEvent::Reveal(range) => this.reveal(range.clone(), window, cx),
            EditorEvent::MenuWanted(at) => cx.emit(NotebookEvent::MenuWanted(*at)),
        });
        let view = CellView {
            cell: Cell { outputs: vec![], ..cell.clone() },
            editor,
            outputs: vec![],
            words: vec![],
            is_open: false,
            is_long: false,
            _changes: changes,
        };
        self.changed_view(view, cell, language, cx)
    }

    fn changed_view(
        &mut self,
        mut view: CellView,
        mut cell: Cell,
        language: &'static str,
        cx: &mut Context<Self>,
    ) -> CellView {
        let outputs = std::mem::take(&mut cell.outputs);
        let is_ahead =
            self.acts.iter().any(|act| matches!(act, Act::Write { cell: other, .. } if *other == cell.id));
        if is_ahead {
            // The extension will hear of it.
            cell.text = std::mem::take(&mut view.cell.text);
        }
        let old = view.editor.read(cx).text();
        if old != cell.text {
            let (range, new) = difference(&old, &cell.text);
            view.editor.update(cx, |editor, cx| editor.update(cx, |e| e.replace(range, new)));
        }
        if view.cell.kind != cell.kind {
            view.editor.update(cx, |editor, cx| editor.set_language(language_of(&cell, language), cx));
        }
        forget(std::mem::replace(&mut view.words, drawn(cell.blocks.clone())), cx);
        view.cell = cell;
        let mut before = std::mem::take(&mut view.outputs);
        for Output { mark, shown } in outputs {
            let output = match shown {
                None => match before.iter().position(|(old, _)| *old == mark) {
                    Some(at) => before.swap_remove(at).1,
                    None => continue,
                },
                Some(Shown::Blocks(blocks)) => OutputView::Blocks(drawn(blocks)),
                Some(Shown::Text { text, is_problem }) => {
                    let text = self.editor_for(&text, "plaintext", cx);
                    text.update(cx, |text, _| text.read_only = true);
                    cx.subscribe(&text, |_, _, event, cx| {
                        if let EditorEvent::MenuWanted(at) = event {
                            cx.emit(NotebookEvent::MenuWanted(*at));
                        }
                    })
                    .detach();
                    OutputView::Text(text, is_problem)
                }
            };
            view.outputs.push((mark, output));
        }
        for (_, output) in before {
            if let OutputView::Blocks(blocks) = output {
                forget(blocks, cx);
            }
        }
        view
    }
}

pub(super) fn forget(blocks: Vec<Drawn>, cx: &mut App) {
    for block in blocks {
        if let Drawn::Picture(image, ..) = block {
            image.remove_asset(cx);
        }
    }
}
