//! Pages with lists and buttons, which an extension describes and the editor draws.

use extension::{Answer, Ask, board::Press};
use gpui::{Context, Entity, Window, prelude::*};

use super::{Viewer, ViewerEvent};
use crate::board::{BoardEvent, BoardView};

impl Viewer {
    pub(super) fn show_board(&mut self, is_there: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !is_there {
            self.board = None;
            return;
        }
        if self.board.is_none() {
            let view = cx.new(|cx| BoardView::new(self.focus.clone(), cx));
            cx.subscribe_in(&view, window, |this, _, event: &BoardEvent, window, cx| match event {
                BoardEvent::Press(press) => this.press(press.clone(), window, cx),
                BoardEvent::Unsaved(is_unsaved) => cx.emit(ViewerEvent::Unsaved(*is_unsaved)),
            })
            .detach();
            self.board = Some(view);
        }
        if let Some(view) = &self.board {
            view.clone().update(cx, |view, cx| view.start_over(cx));
        }
    }

    pub fn board(&self) -> Option<&Entity<BoardView>> {
        self.board.as_ref()
    }

    /// Tells the extension what was pressed, and shows the page that it answers with.
    fn press(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        let opening = self.opening;
        let answer = self.ask(Ask::Press(press));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(view) = this.board.clone().filter(|_| this.opening == opening) else { return };
                match answer {
                    Ok(Answer::Board(mut board)) => {
                        let page = std::mem::take(&mut board.show);
                        if page.starts_with("https://") {
                            cx.emit(ViewerEvent::ShowElsewhere(page));
                        }
                        if board.has_changed_files {
                            cx.emit(ViewerEvent::FilesChanged);
                        }
                        view.update(cx, |view, cx| view.show(*board, window, cx));
                    }
                    Ok(Answer::Failed { reason }) => this.fail(reason.trim_end_matches('.').to_owned(), cx),
                    _ => this.fail("the extension gave no answer".into(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
