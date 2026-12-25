//! Forms and notebooks, which an extension describes and the editor draws.

use extension::{Answer, Ask, form::Fill, notebook::Work};
use futures::channel::oneshot;
use gpui::{App, Context, Entity, Window, prelude::*};

use super::{Viewer, ViewerEvent};
use crate::{
    form::{FormEvent, FormView},
    notebook::{NotebookEvent, NotebookView},
    workspace::form_files::difference,
};

impl Viewer {
    pub(super) fn show_form(
        &mut self,
        files: Option<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(files) = files else {
            self.form = None;
            return;
        };
        if self.form.is_none() {
            let view = cx.new(|cx| FormView::new(self.focus.clone(), cx));
            cx.subscribe_in(&view, window, |_, _, event: &FormEvent, _, cx| {
                cx.emit(ViewerEvent::Fill(event.0.clone()));
            })
            .detach();
            self.form = Some((view, files));
        }
        if let Some((view, _)) = &self.form {
            view.clone().update(cx, |view, cx| view.start_over(cx));
        }
    }

    pub(super) fn show_notebook(&mut self, is_there: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !is_there {
            self.notebook = None;
            return;
        }
        if self.notebook.is_none() {
            let view = cx.new(|cx| NotebookView::new(self.focus.clone(), cx));
            let word_wrap = self.text.read(cx).word_wrap;
            let typing = self.text.read(cx).typing();
            view.update(cx, |view, cx| {
                view.set_word_wrap(word_wrap, cx);
                view.set_typing(typing.close_pairs, typing.indent_more, cx);
            });
            cx.subscribe_in(&view, window, |this, _, event: &NotebookEvent, window, cx| match event {
                NotebookEvent::Work => this.work(window, cx),
                NotebookEvent::Start(start) => cx.emit(ViewerEvent::Start(start.clone())),
                NotebookEvent::ChoosePython(path) => cx.emit(ViewerEvent::ChoosePython(path.clone())),
                NotebookEvent::MenuWanted(at) => cx.emit(ViewerEvent::MenuWanted(*at)),
            })
            .detach();
            self.notebook = Some(view);
        }
        self.known = (None, self.text.read(cx).editor().snapshot().version());
        if let Some(view) = &self.notebook {
            view.clone().update(cx, |view, cx| view.start_over(cx));
        }
    }

    pub fn notebook(&self) -> Option<&Entity<NotebookView>> {
        self.notebook.as_ref()
    }

    /// Tells the extension what was done in a notebook, and puts the new text into the editor.
    pub(super) fn work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.notebook.clone() else { return };
        let acts = view.update(cx, |view, _| view.take_acts());
        let text = Some(self.text.read(cx).text()).filter(|text| Some(text) != self.known.0.as_ref());
        if text.is_some() {
            self.known.0.clone_from(&text);
        }
        let opening = self.opening;
        let answer = self.ask(Ask::Work(Work { text, acts }));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.opening != opening {
                    return;
                }
                match answer {
                    Ok(Answer::Notebook(mut book)) => {
                        this.about.clone_from(&book.about);
                        if let Some(new) = book.text.take() {
                            let old = this.text.read(cx).text();
                            // Something else may have changed it meanwhile, which then counts.
                            if Some(&old) == this.known.0.as_ref() {
                                let (range, part) = difference(&old, &new);
                                this.text.update(cx, |text, cx| text.update(cx, |e| e.replace(range, part)));
                                this.known = (Some(new), this.text.read(cx).editor().snapshot().version());
                            }
                        }
                        view.update(cx, |view, cx| view.show(*book, window, cx));
                        if !view.read(cx).is_ahead() {
                            this.waiting.drain(..).for_each(|waiting| waiting.send(()).unwrap_or(()));
                        }
                    }
                    Ok(Answer::Failed { reason }) => this.fail(reason.trim_end_matches('.').to_owned(), cx),
                    _ => this.fail("the extension gave no answer".into(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ends when the text has everything that was typed in a notebook. None if it does already.
    pub fn settle(&mut self, cx: &App) -> Option<oneshot::Receiver<()>> {
        self.notebook.as_ref().filter(|view| self.is_shown() && view.read(cx).is_ahead())?;
        let (sender, settled) = oneshot::channel();
        self.waiting.push(sender);
        Some(settled)
    }

    /// Whether a form was not filled before. Only true once.
    pub fn is_first_look(&mut self) -> bool {
        !std::mem::replace(&mut self.was_filled, true)
    }

    /// The names of the files that a form writes.
    pub fn form_files(&self) -> &[String] {
        self.form.as_ref().map_or(&[], |(_, files)| files)
    }

    pub fn form(&self) -> Option<&Entity<FormView>> {
        self.form.as_ref().map(|(view, _)| view)
    }

    /// Asks the extension to fill the form.
    pub fn fill(&mut self, fill: Fill, cx: &mut Context<Self>) {
        let opening = self.opening;
        let answer = self.ask_with_files(Ask::Fill(fill), cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                let Some((view, _)) = this.form.clone().filter(|_| this.opening == opening) else { return };
                match answer {
                    Some(Answer::Form(mut form)) => {
                        let files = std::mem::take(&mut form.files);
                        // While the mouse still moves a slider, the texts wait.
                        if view.update(cx, |view, cx| view.show(*form, cx)) && !files.is_empty() {
                            cx.emit(ViewerEvent::Filled(files));
                        }
                        // After the texts have changed.
                        view.update(cx, |view, cx| view.go_on(cx));
                    }
                    Some(Answer::Failed { reason }) => this.fail(reason, cx),
                    _ => this.fail("the extension gave no answer".into(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
