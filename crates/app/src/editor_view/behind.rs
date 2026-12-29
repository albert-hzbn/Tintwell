//! Commands that take a moment in large texts. They run in the background, on a copy of the text.

use std::{
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use editor::{Editor, Selection};
use futures::{
    FutureExt,
    channel::oneshot,
    future::{Shared, join_all},
};
use gpui::{App, AppContext, Context};
use text::Change;

use super::EditorView;
use crate::clipboard::{self, Pasted};

/// Work on texts up to this many bytes is done at once, which takes less than a frame.
pub const AT_ONCE: usize = 1_000_000;
/// With more cursors than this, commands count as work on a large text.
const MANY_CURSORS: usize = 10_000;
/// After this long the window says that something is going on.
const SLOW: Duration = Duration::from_millis(250);

type Command = Arc<dyn Fn(&mut Editor) -> Vec<Change> + Send + Sync>;
type Copies = Box<dyn FnOnce(&mut App)>;
pub type Done = Shared<oneshot::Receiver<()>>;

/// A command that runs in the background. Taking it out of the list cancels it.
pub(super) struct Work {
    id: usize,
    command: Command,
    /// What it pastes, if that has to arrive first.
    needs: Option<Pasted>,
    /// What it works on, with the selection that it is about. None before it is its turn.
    before: Option<Editor>,
    /// What the user does next builds on it.
    in_order: bool,
    is_slow: bool,
    /// Copies what it has found.
    copies: Option<Copies>,
    /// Ends when nothing is left to wait for.
    done: Done,
}

/// Whether copying takes the line of the cursor, since nothing is selected.
pub(super) fn copies_line(editor: &Editor, single_line: bool) -> bool {
    !single_line && matches!(editor.selections(), [one] if one.is_empty())
}

impl EditorView {
    /// Runs what a key or menu stands for. It does not hold up the window if it is said to be large, or if much
    /// is selected. What is done next has to call `catch_up` first.
    pub fn run(
        &mut self,
        command: impl Fn(&mut Editor) -> Vec<Change> + Send + Sync + 'static,
        is_large: bool,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || !(is_large || self.is_much_selected()) {
            return self.run_in_turn(command, cx);
        }
        self.finish_if_moved(cx);
        drop(self.start(Arc::new(command), None, true, cx));
    }

    /// Runs something quick, after what was started before it. The window does not wait for that.
    pub(super) fn run_in_turn(
        &mut self,
        command: impl Fn(&mut Editor) -> Vec<Change> + Send + Sync + 'static,
        cx: &mut Context<Self>,
    ) {
        self.finish_if_moved(cx);
        match self.is_working_in_order() {
            true => drop(self.start(Arc::new(command), None, true, cx)),
            false => self.update(cx, command),
        }
    }

    /// Selects what the mouse says, also while something is going on.
    pub(super) fn select_by_hand(&mut self, selections: Vec<Selection>) {
        self.editor.select(selections);
        self.note_move();
    }

    /// Remembers that the cursor is not where the commands that still run will leave it.
    pub(super) fn note_move(&mut self) {
        self.has_moved = self.is_working_in_order();
    }

    /// What is done next is then about the place of the cursor now, so that the commands before it have to end.
    pub(super) fn finish_if_moved(&mut self, cx: &mut Context<Self>) {
        if self.has_moved {
            self.catch_up(cx);
        }
    }

    /// Copies what will be selected once the commands before are done, or returns false if nothing has to wait.
    pub(super) fn copy_in_turn(&mut self, cx: &mut Context<Self>) -> bool {
        self.finish_if_moved(cx);
        if !self.is_working_in_order() {
            return false;
        }
        let view = cx.weak_entity();
        let hurry = move |cx: &mut App| drop(view.update(cx, |view, cx| view.catch_up(cx)));
        let copy = clipboard::copy_soon(Rc::new(hurry), cx);
        let found = Arc::new(Mutex::new(None));
        let (keep, single_line) = (found.clone(), self.single_line);
        let look = move |e: &mut Editor| {
            let whole_lines = copies_line(e, single_line);
            *keep.lock().unwrap() = Some((e.copy(), whole_lines));
            vec![]
        };
        drop(self.start(Arc::new(look), None, true, cx));
        if let Some(work) = self.working.last_mut() {
            work.copies = Some(Box::new(move |cx| {
                if let Some((text, whole_lines)) = found.lock().unwrap().take() {
                    copy(text, whole_lines, cx);
                }
            }));
        }
        true
    }

    /// Has to come before pasting here, since the clipboard can not ask this view while it is busy with a key.
    pub(super) fn finish_copying(&mut self, cx: &mut Context<Self>) {
        if self.working.iter().any(|work| work.copies.is_some()) {
            self.catch_up(cx);
        }
    }

    pub(super) fn is_working_in_order(&self) -> bool {
        self.working.iter().any(|work| work.in_order)
    }

    /// Runs a command once what it pastes has arrived, which may take as long as the program it comes from.
    pub(super) fn run_when_here(
        &mut self,
        command: impl Fn(&mut Editor) -> Vec<Change> + Send + Sync + 'static,
        needs: Pasted,
        cx: &mut Context<Self>,
    ) {
        if !self.read_only {
            self.finish_if_moved(cx);
            drop(self.start(Arc::new(command), Some(needs), true, cx));
        }
    }

    /// Runs a command that is about the whole text, whatever the user does meanwhile. If the text changes, the
    /// command starts again with the new one, so that nothing gets lost. The view stays where it is. Returns
    /// what to wait for, or nothing if it is done already.
    pub fn run_behind(
        &mut self,
        command: impl Fn(&mut Editor) -> Vec<Change> + Send + Sync + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Done> {
        if self.read_only {
            return None;
        }
        if self.editor.buffer().len() <= AT_ONCE {
            let changes = command(&mut self.editor);
            self.finish(changes, false, cx);
            return None;
        }
        Some(self.start(Arc::new(command), None, false, cx))
    }

    /// Finishes what was started before, so that a key means what it would have meant without any waiting.
    pub(super) fn catch_up(&mut self, cx: &mut Context<Self>) {
        while let Some(index) = self.working.iter().position(|work| work.in_order) {
            let mut work = self.working.remove(index);
            if let Some(needs) = work.needs.take() {
                cx.foreground_executor().block_on(needs.arrives());
            }
            // A click may have moved the cursor since then, and it stays where it is.
            let version = self.editor.buffer().version();
            let before = work.before.filter(|before| before.buffer().version() == version);
            if let Some(before) = before {
                let mut after = before.clone();
                let changes = (work.command)(&mut after);
                if self.editor.take_over(&before, after.clone(), &changes).is_ok() {
                    self.hand_on(after);
                    self.finish(changes, true, cx);
                    work.copies.into_iter().for_each(|copy| copy(cx));
                    continue;
                }
            }
            let changes = (work.command)(&mut self.editor);
            self.finish(changes, true, cx);
            work.copies.into_iter().for_each(|copy| copy(cx));
        }
        self.has_moved = false;
    }

    /// The next command is about the selection that the one before it leaves, even if a click moved the cursor.
    fn hand_on(&mut self, after: Editor) {
        if let Some(next) = self.working.iter_mut().find(|work| work.in_order) {
            next.before = Some(after);
        }
    }

    /// Waits for everything that runs in the background.
    pub fn when_done(&self) -> Option<impl Future<Output = ()> + use<>> {
        let all: Vec<_> = self.working.iter().map(|work| work.done.clone()).collect();
        (!all.is_empty()).then(|| join_all(all).map(drop))
    }

    /// Whether something has been going on for so long that people wonder.
    pub fn is_slow(&self) -> bool {
        self.working.iter().any(|work| work.is_slow)
    }

    /// Whether putting together what is copied takes a moment.
    pub(super) fn copies_much(&self) -> bool {
        let line = || {
            let text = self.editor.snapshot();
            text.rope().line(text.rope().byte_to_line(self.editor.newest().head)).len_bytes()
        };
        self.is_much_selected() || self.editor.selections().iter().all(|s| s.is_empty()) && line() > AT_ONCE
    }

    fn is_much_selected(&self) -> bool {
        let selections = self.editor.selections();
        selections.len() > MANY_CURSORS || selections.iter().map(|s| s.range().len()).sum::<usize>() > AT_ONCE
    }

    fn start(
        &mut self,
        command: Command,
        needs: Option<Pasted>,
        in_order: bool,
        cx: &mut Context<Self>,
    ) -> Done {
        self.last_work += 1;
        let id = self.last_work;
        let (ends, done) = oneshot::channel::<()>();
        let done = done.shared();
        let earlier = self.working.iter().rev().find(|work| work.in_order && in_order);
        let earlier = earlier.map(|work| work.done.clone());
        let before = earlier.is_none().then(|| self.editor.clone());
        if in_order && earlier.is_none() {
            self.has_moved = false;
        }
        let work = Work {
            id,
            command: command.clone(),
            needs: needs.clone(),
            before,
            in_order,
            is_slow: false,
            copies: None,
            done: done.clone(),
        };
        self.working.push(work);
        cx.spawn(async move |this, cx| {
            // Whoever waits hears of it when this is dropped.
            let _ends = ends;
            if let Some(earlier) = earlier {
                let _ = earlier.await;
            }
            if let Some(needs) = needs {
                needs.arrives().await;
            }
            loop {
                let before = this.update(cx, |this, _| {
                    let editor = this.editor.clone();
                    let work = this.working.iter_mut().find(|work| work.id == id)?;
                    // The cursor may have moved already.
                    let version = editor.buffer().version();
                    let known = work.before.take().filter(|known| known.buffer().version() == version);
                    let before = known.unwrap_or(editor);
                    work.before = Some(before.clone());
                    Some(before)
                });
                let Ok(Some(before)) = before else { return };
                let command = command.clone();
                let work = cx.background_spawn(async move {
                    let mut after = before.clone();
                    let changes = command(&mut after);
                    let next = in_order.then(|| after.clone());
                    (before, after, next, changes)
                });
                let (before, after, next, changes) = work.await;
                let is_over = this.update(cx, |this, cx| {
                    if !this.is_working(id) {
                        return true;
                    }
                    let old = this.editor.take_over(&before, after, &changes);
                    let is_taken = old.is_ok();
                    // Letting go of a large text takes a moment too.
                    cx.background_spawn(async move { drop((old, before)) }).detach();
                    if is_taken {
                        let index = this.working.iter().position(|work| work.id == id);
                        let copies = index.and_then(|index| this.working.remove(index).copies);
                        if let Some(next) = next {
                            this.hand_on(next);
                        }
                        this.finish(changes, in_order, cx);
                        copies.into_iter().for_each(|copy| copy(cx));
                    }
                    is_taken
                });
                if is_over.unwrap_or(true) {
                    return;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLOW).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(work) = this.working.iter_mut().find(|work| work.id == id) {
                    work.is_slow = true;
                    cx.notify();
                }
            });
        })
        .detach();
        done
    }

    fn is_working(&self, id: usize) -> bool {
        self.working.iter().any(|work| work.id == id)
    }

    fn finish(&mut self, changes: Vec<Change>, shows_cursor: bool, cx: &mut Context<Self>) {
        if !changes.is_empty() {
            self.composing = None;
            self.matches.clear();
        }
        if shows_cursor {
            self.keep_cursor();
            self.reveal = true;
        }
        self.report(changes, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use text::Buffer;

    #[gpui::test]
    fn what_takes_long_is_said_until_it_is_done(cx: &mut TestAppContext) {
        let text = "line\n".repeat(AT_ONCE / 4);
        let view = cx.new(|cx| EditorView::new(Editor::new(Buffer::new(&text)), cx));
        let (ends, done) = oneshot::channel::<()>();
        view.update(cx, |view, cx| {
            // Something before it that takes as long as this test wants.
            view.working.push(Work {
                id: 0,
                command: Arc::new(|_| vec![]),
                needs: None,
                before: None,
                in_order: true,
                is_slow: false,
                copies: None,
                done: done.shared(),
            });
            view.run(|e| e.trim_trailing_whitespace(), true, cx);
        });
        cx.executor().advance_clock(SLOW / 2);
        assert!(!view.read_with(cx, |view, _| view.is_slow()));
        cx.executor().advance_clock(SLOW);
        assert!(view.read_with(cx, |view, _| view.is_slow()));
        view.update(cx, |view, _| view.working.retain(|work| work.id != 0));
        drop(ends);
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, _| !view.is_slow() && view.working.is_empty()));
    }

    /// A view, and what another program is asked to paste into it, which it sends after a second.
    fn waiting_paste(cx: &mut TestAppContext, sent: Option<&'static str>) -> gpui::Entity<EditorView> {
        let view = cx.new(|cx| EditorView::new(Editor::new(Buffer::new("one two")), cx));
        let timer = cx.executor().timer(Duration::from_secs(1));
        let reading = cx.executor().spawn(async move {
            timer.await;
            Ok(sent.map(|text| gpui::ClipboardItem::new_string(text.into())))
        });
        view.update(cx, |view, cx| {
            view.editor.select(vec![Selection::cursor(3)]);
            view.paste_item(Pasted::from(reading).unwrap(), cx);
        });
        view
    }

    fn text(view: &gpui::Entity<EditorView>, cx: &TestAppContext) -> String {
        view.read_with(cx, |view, _| view.editor.snapshot().rope().to_string())
    }

    #[gpui::test]
    fn the_window_does_not_wait_for_what_another_program_sends(cx: &mut TestAppContext) {
        let view = waiting_paste(cx, Some(" and"));
        cx.executor().advance_clock(SLOW * 2);
        assert!(view.read_with(cx, |view, _| view.is_slow()));
        assert_eq!(text(&view, cx), "one two");
        cx.executor().advance_clock(Duration::from_secs(1));
        assert_eq!(text(&view, cx), "one and two");
        assert!(view.read_with(cx, |view, _| view.working.is_empty()));
    }

    #[gpui::test]
    fn nothing_is_pasted_if_the_other_program_sends_nothing(cx: &mut TestAppContext) {
        let view = waiting_paste(cx, None);
        cx.executor().advance_clock(Duration::from_secs(2));
        assert_eq!(text(&view, cx), "one two");
        assert!(view.read_with(cx, |view, _| view.working.is_empty()));
    }

    #[gpui::test]
    fn what_is_typed_after_pasting_comes_after_it(cx: &mut TestAppContext) {
        let view = waiting_paste(cx, Some(" and"));
        view.update(cx, |view, cx| view.run(|e| e.paste(" then"), false, cx));
        assert_eq!(text(&view, cx), "one two", "nothing waits");
        cx.executor().advance_clock(Duration::from_secs(2));
        assert_eq!(text(&view, cx), "one and then two");
    }

    #[gpui::test]
    fn what_is_typed_somewhere_else_after_pasting_stays_there(cx: &mut TestAppContext) {
        let view = cx.new(|cx| EditorView::new(Editor::new(Buffer::new("one two")), cx));
        let reading =
            cx.executor().spawn(async { Ok(Some(gpui::ClipboardItem::new_string("pasted ".into()))) });
        // The window waits here, since the key is about another place than the paste.
        cx.executor().allow_parking();
        view.update(cx, |view, cx| {
            view.paste_item(Pasted::from(reading).unwrap(), cx);
            view.select_by_hand(vec![Selection::cursor(7)]);
            view.run(|e| e.paste("!"), false, cx);
        });
        assert_eq!(text(&view, cx), "pasted one two!");
        cx.run_until_parked();
        assert_eq!(text(&view, cx), "pasted one two!");
    }
}
