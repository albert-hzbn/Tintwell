//! What the keys and buttons do: going between cells, running, adding and changing them.

use extension::notebook::{Act, Kind};
use gpui::Focusable;
use gpui::{Context, Window, prelude::*};

use super::{AcceptPython, CancelPython, Leave, NotebookEvent, NotebookView, RunNext};
use crate::editor_view::EditorView;

impl NotebookView {
    /// How far it is scrolled: the first cell that can be seen, and how much of it cannot.
    pub fn top(&self) -> (usize, f32) {
        let top = self.list.logical_scroll_top();
        (top.item_ix, top.offset_in_item.into())
    }

    pub fn chosen(&self) -> Option<usize> {
        self.chosen.and_then(|id| self.index(id))
    }

    pub fn choose(&mut self, id: u64, cx: &mut Context<Self>) {
        self.chosen = Some(id);
        if let Some(index) = self.index(id) {
            self.list.scroll_to_reveal_item(index);
        }
        cx.notify();
    }

    pub fn type_in(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.index(id) {
            let view = &mut self.cells[index];
            view.is_open = true;
            window.focus(&view.editor.focus_handle(cx), cx);
            self.choose(id, cx);
        }
    }

    pub(super) fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(at) = self.chosen() else { return };
        if let Some(view) = self.cells.get(at.saturating_add_signed(by)) {
            self.choose(view.cell.id, cx);
        }
    }

    pub(super) fn leave(&mut self, _: &Leave, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Runs the chosen cell. For words, this shows how they look.
    pub fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.chosen() else { return };
        let view = &mut self.cells[at];
        let id = view.cell.id;
        if view.cell.kind == Kind::Code {
            self.act(Act::Run { cells: vec![id] }, cx);
        } else {
            view.is_open = false;
            if self.typed_in(window, cx).is_some() {
                window.focus(&self.focus, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn run_next(&mut self, _: &RunNext, window: &mut Window, cx: &mut Context<Self>) {
        let was_typing = self.typed_in(window, cx).is_some();
        self.run(window, cx);
        match self.chosen().and_then(|at| self.cells.get(at + 1)) {
            Some(view) => {
                let (id, kind) = (view.cell.id, view.cell.kind);
                match was_typing && kind == Kind::Code {
                    true => self.type_in(id, window, cx),
                    false => {
                        window.focus(&self.focus, cx);
                        self.choose(id, cx);
                    }
                }
            }
            None => self.add(true, Kind::Code, true, cx),
        }
    }

    pub fn run_all(&mut self, cx: &mut Context<Self>) {
        let cells = self.cells.iter().map(|view| view.cell.id).collect();
        self.act(Act::Run { cells }, cx);
    }

    /// Adds a cell below the chosen one, or above it.
    pub fn add(&mut self, below: bool, kind: Kind, and_type: bool, cx: &mut Context<Self>) {
        let at = self.chosen().map(|at| if below { at + 1 } else { at }).unwrap_or(0);
        let after = at.checked_sub(1).and_then(|at| self.cells.get(at)).map(|view| view.cell.id);
        self.is_adding = true;
        self.wants_typing = and_type;
        self.act(Act::Add { after, kind }, cx);
    }

    pub(super) fn with_chosen(&mut self, act: impl FnOnce(u64) -> Act, cx: &mut Context<Self>) {
        if let Some(cell) = self.chosen {
            self.act(act(cell), cx);
        }
    }

    pub fn change(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.with_chosen(|cell| Act::Change { cell, kind }, cx);
    }

    /// Goes to the next cell from the first or last line of one.
    pub(super) fn step_out(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.typed_in(window, cx) else { return };
        let is_at_end = {
            let editor = editor.read(cx).editor();
            let line = if down { editor.snapshot().rope().len_lines() - 1 } else { 0 };
            editor.selections().len() == 1 && editor.position().line == line
        };
        let next = self.chosen().map(|at| at.saturating_add_signed(if down { 1 } else { -1 }));
        let Some(view) = next.filter(|_| is_at_end).and_then(|at| self.cells.get(at)) else { return };
        let (id, kind, editor) = (view.cell.id, view.cell.kind, view.editor.clone());
        if Some(id) == self.chosen {
            return;
        }
        cx.stop_propagation();
        if kind == Kind::Words {
            window.focus(&self.focus, cx);
            return self.choose(id, cx);
        }
        let end = if down { 0 } else { editor.read(cx).editor().snapshot().len() };
        editor.update(cx, |editor, cx| editor.show(end..end, cx));
        self.type_in(id, window, cx);
    }

    pub(super) fn type_python(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| EditorView::single_line("Path of Python, or nothing for the usual one", cx));
        input.update(cx, |input, cx| input.set_text(&self.chosen_python, cx));
        window.focus(&input.focus_handle(cx), cx);
        self.python = Some(input);
        cx.notify();
    }

    pub(super) fn accept_python(&mut self, _: &AcceptPython, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.python.take() else { return };
        self.chosen_python = input.read(cx).text().trim().to_owned();
        cx.emit(NotebookEvent::ChoosePython(self.chosen_python.clone()));
        window.focus(&self.focus, cx);
        self.act(Act::Restart, cx);
    }

    pub(super) fn cancel_python(&mut self, _: &CancelPython, window: &mut Window, cx: &mut Context<Self>) {
        self.python = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }
}
