//! What each command does, and when it can be used.

use editor::Editor;
use gpui::{Action, App, Context, Focusable, Window, prelude::*};

use super::{Place, Workspace, notices::NoticeAction, options::ZOOM_STEP};
use crate::{
    commands::*,
    editor_view::{AT_ONCE, Folding, Redo, Undo},
    file::{self},
    problem::Severity,
    settings::AutoSave,
};

impl Workspace {
    pub(super) fn about(&mut self, _: &About, _: &mut Window, cx: &mut Context<Self>) {
        let text = concat!("Tintwell ", env!("CARGO_PKG_VERSION"));
        self.notify(Severity::Info, text, NoticeAction::None, cx);
    }

    fn toggle_comment(&mut self, block: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.text_to_change(window, cx) else { return };
        let is_file = text == *self.editor();
        let comments = file::comments(if is_file { self.tab().language } else { text.read(cx).language() });
        let toggle = move |e: &mut Editor| {
            if block { e.toggle_block_comment(comments) } else { e.toggle_line_comment(comments) }
        };
        text.update(cx, |e, cx| e.run(toggle, false, cx));
    }

    fn step_problem(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.editor().update(cx, |e, cx| {
            if let Some(range) = e.next_problem(forward) {
                e.show(range.start..range.start, cx);
            }
        });
        window.focus(&self.editor().focus_handle(cx), cx);
    }

    fn fold(&mut self, how: Folding, cx: &mut Context<Self>) {
        self.editor().update(cx, |editor, cx| editor.fold(how, cx));
    }

    /// Whether a command would do anything now.
    pub fn is_enabled(&self, action: &dyn Action, cx: &App) -> bool {
        if action.as_any().is::<Save>()
            && self.active_viewer().is_some_and(|v| v.read(cx).form().is_some() || v.read(cx).is_program())
        {
            return true;
        }
        let is_notebook = self.active_viewer().is_some_and(|v| v.read(cx).notebook().is_some());
        if is_notebook {
            let any = action.as_any();
            let not_here = [Find.name(), FindNext.name(), FindPrevious.name(), GoToLine.name()];
            if not_here.contains(&action.name()) || any.is::<Replace>() || any.is::<ChangeLanguage>() {
                return false;
            }
            // Which cell it is about is only known when it happens.
            if any.is::<Undo>() || any.is::<Redo>() || action.name().starts_with("document::") {
                return true;
            }
        }
        if let Some(viewer) = self.active_viewer().filter(|_| !is_notebook)
            && !works_in_viewer(action, viewer.read(cx).has_pages())
        {
            return false;
        }
        let action = action.as_any();
        let tab = self.tab();
        let editor = tab.editor.read(cx);
        let comments = file::comments(tab.language);
        if action.is::<Undo>() {
            editor.editor().buffer().can_undo()
        } else if action.is::<Redo>() {
            editor.editor().buffer().can_redo()
        } else if action.is::<Revert>() {
            !matches!(tab.file, Place::New | Place::Changes(_))
        } else if action.is::<CopyPath>() || action.is::<CopyRelativePath>() {
            !matches!(tab.file, Place::New)
        } else if action.is::<OpenPreview>() {
            matches!(tab.file, Place::Local(_) | Place::Remote(_))
        } else if action.is::<RevealFile>() {
            tab.path().is_some()
        } else if action.is::<BrowseHost>() || action.is::<DownloadFile>() {
            self.connection().is_some()
        } else if action.is::<Disconnect>() {
            self.connection().is_some() || self.is_connecting()
        } else if action.is::<ReopenClosedTab>() {
            !self.closed.is_empty()
        } else if action.is::<NextProblem>() || action.is::<PreviousProblem>() {
            editor.has_problems()
        } else if action.is::<ShowChanges>() {
            self.can_show_changes(cx)
        } else if action.is::<ChangedFiles>() || action.is::<ShowRepository>() {
            self.git.repository.is_some()
        } else if action.is::<NextChange>() || action.is::<PreviousChange>() {
            editor.has_changes()
        } else if action.is::<UndoGitChange>() {
            editor.has_changes() && !editor.read_only
        } else if action.is::<UnfoldBlock>() || action.is::<UnfoldAll>() {
            editor.has_folds()
        } else if action.is::<ToggleLineComment>() {
            comments.line.is_some() || comments.block.is_some()
        } else if action.is::<ToggleBlockComment>() {
            comments.block.is_some()
        } else if action.is::<ShowInTree>() {
            self.path_in_folder().is_some()
        } else if action.is::<CloseOtherTabs>() {
            self.tabs.len() > 1
        } else if action.is::<CloseTabsToTheRight>() {
            self.active + 1 < self.tabs.len()
        } else if action.is::<CloseTabsToTheLeft>() {
            self.active > 0
        } else if action.is::<CloseSavedTabs>() {
            self.tabs.iter().any(|tab| !tab.dirty.1)
        } else if action.is::<NextTab>() || action.is::<PreviousTab>() {
            self.tabs.len() > 1
        } else if action.is::<ShrinkSelection>() {
            editor.editor().can_shrink()
        } else if action.is::<NextTerminal>() || action.is::<CloseOtherTerminals>() {
            self.panels.terminals.len() > 1
        } else if action.is::<ClearTerminal>()
            || action.is::<CloseTerminal>()
            || action.is::<CloseAllTerminals>()
        {
            !self.panels.terminals.is_empty()
        } else if action.is::<KeepAiEdit>() || action.is::<UndoAiEdit>() {
            self.is_reviewing()
        } else if action.is::<StopAnswer>() {
            self.is_ai_busy()
        } else if action.is::<FixProblem>() {
            editor.has_problems()
        } else {
            true
        }
    }

    /// Whether a setting in a menu is on.
    pub(crate) fn is_checked(&self, action: &dyn Action, _: &App) -> bool {
        let action = action.as_any();
        action.is::<ToggleLineNumbers>() && self.settings.line_numbers
            || action.is::<ToggleWordWrap>() && self.settings.word_wrap
            || action.is::<ToggleStatusBar>() && self.settings.status_bar
            || action.is::<ToggleWhitespace>() && self.settings.looks.whitespace
            || action.is::<ToggleIndentGuides>() && self.settings.looks.guides
            || action.is::<ToggleMinimap>() && self.settings.looks.minimap
            || action.is::<ToggleHeaders>() && self.settings.looks.headers
            || action.is::<TogglePathBar>() && self.settings.path_bar
            || action.is::<ToggleTreeSide>() && self.settings.tree_right
            || action.is::<ToggleZen>() && self.is_zen()
            || action.is::<ToggleAutoSave>() && self.settings.auto_save != AutoSave::Off
            || action.is::<ToggleHiddenFiles>() && self.settings.hidden_files
            || action.is::<ToggleFileTree>() && self.file_tree().is_some()
            || action.is::<ToggleTerminal>() && self.panels.terminal_visible
            || action.is::<ToggleAssistant>() && self.assistant.visible
    }

    pub(super) fn actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        let mut root = root
            .on_action(cx.listener(Self::new_file))
            .on_action(cx.listener(Self::new_window))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::open_recent))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::save_all))
            .on_action(cx.listener(Self::revert))
            .on_action(cx.listener(Self::copy_path))
            .on_action(cx.listener(Self::copy_relative_path))
            .on_action(cx.listener(Self::reveal_file))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::close_all_tabs))
            .on_action(cx.listener(|this, _: &CloseOtherTabs, window, cx| {
                let active = this.active;
                this.close_where(|i, _| i != active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTabsToTheRight, window, cx| {
                let active = this.active;
                this.close_where(|i, _| i > active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTabsToTheLeft, window, cx| {
                let active = this.active;
                this.close_where(|i, _| i < active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseSavedTabs, window, cx| {
                this.close_where(|_, tab| !tab.dirty.1, window, cx)
            }))
            .on_action(cx.listener(Self::reopen_closed_tab))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::find_in_files))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::go_to_file))
            .on_action(cx.listener(Self::go_to_line))
            .on_action(cx.listener(Self::change_language))
            .on_action(cx.listener(Self::pick_theme))
            .on_action(
                cx.listener(|this, _: &ToggleLineNumbers, _, cx| this.toggle(|s| &mut s.line_numbers, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleWordWrap, _, cx| this.toggle(|s| &mut s.word_wrap, cx)))
            .on_action(cx.listener(|this, _: &ToggleStatusBar, _, cx| this.toggle(|s| &mut s.status_bar, cx)))
            .on_action(
                cx.listener(|this, _: &ToggleWhitespace, _, cx| this.toggle(|s| &mut s.looks.whitespace, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleIndentGuides, _, cx| this.toggle(|s| &mut s.looks.guides, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleMinimap, _, cx| this.toggle(|s| &mut s.looks.minimap, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleHeaders, _, cx| this.toggle(|s| &mut s.looks.headers, cx)),
            )
            .on_action(cx.listener(|this, _: &TogglePathBar, _, cx| this.toggle(|s| &mut s.path_bar, cx)))
            .on_action(cx.listener(|this, _: &ToggleTreeSide, _, cx| this.toggle(|s| &mut s.tree_right, cx)))
            .on_action(cx.listener(Self::toggle_zen))
            .on_action(cx.listener(Self::change_indentation))
            .on_action(cx.listener(Self::toggle_auto_save))
            .on_action(cx.listener(Self::show_settings))
            .on_action(cx.listener(Self::about))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.pick_command("Type a command", window, cx)
            }))
            .on_action(cx.listener(|this, _: &KeyboardShortcuts, window, cx| {
                this.pick_command("Look up a shortcut", window, cx)
            }))
            .on_action(cx.listener(Self::change_shortcut))
            .on_action(cx.listener(Self::open_shortcuts_file))
            .on_action(cx.listener(|this, _: &NextProblem, window, cx| this.step_problem(true, window, cx)))
            .on_action(
                cx.listener(|this, _: &PreviousProblem, window, cx| this.step_problem(false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &FoldBlock, _, cx| this.fold(Folding::Fold, cx)))
            .on_action(cx.listener(|this, _: &UnfoldBlock, _, cx| this.fold(Folding::Unfold, cx)))
            .on_action(cx.listener(|this, _: &FoldAll, _, cx| this.fold(Folding::FoldAll, cx)))
            .on_action(cx.listener(|this, _: &UnfoldAll, _, cx| this.fold(Folding::UnfoldAll, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.step_tab(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.step_tab(-1, window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(1. / ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| match this.active_viewer() {
                Some(viewer) => viewer.clone().update(cx, |v, cx| v.reset_zoom(cx)),
                None => this.set_zoom(1., cx),
            }))
            .on_action(cx.listener(|_, _: &ToggleFullScreen, window, _| window.toggle_fullscreen()))
            .on_action(cx.listener(|this, _: &ToggleHiddenFiles, _, cx| this.toggle_hidden_files(cx)))
            .on_action(
                cx.listener(|this, _: &ToggleLineComment, window, cx| this.toggle_comment(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleBlockComment, window, cx| this.toggle_comment(true, window, cx)),
            );
        macro_rules! handle {
            ($action:ident) => {
                root = root.on_action(cx.listener(|this, _: &$action, window, cx| {
                    if let Some(text) = this.text_to_change(window, cx) {
                        text.update(cx, |e, cx| {
                            let is_large = may_change_everything(&$action, e.editor());
                            e.run(<$action as DocumentAction>::COMMAND, is_large, cx)
                        });
                    }
                }));
            };
        }
        for_each_document_command!(handle);
        let root = Self::git_actions(Self::split_actions(root, cx), cx);
        let root = Self::folder_actions(Self::remote_actions(root, cx), cx);
        let root = Self::extension_actions(Self::frame_actions(root, cx), cx);
        Self::menu_actions(Self::assistant_actions(Self::panel_actions(root, cx), cx), cx)
    }
}

/// Whether a command goes through the whole text, and that is large.
fn may_change_everything(action: &dyn Action, editor: &Editor) -> bool {
    let action = action.as_any();
    let is_whole = action.is::<TrimTrailingWhitespace>()
        || action.is::<IndentWithSpaces>()
        || action.is::<IndentWithTabs>()
        || action.is::<SwitchLineBreaks>()
        // Without a selection these are about all lines.
        || action.is::<SortLines>()
        || action.is::<SortLinesDescending>()
        || action.is::<RemoveDuplicateLines>();
    is_whole && editor.buffer().len() > AT_ONCE
}

/// Whether a command makes sense for pages that an extension shows.
fn works_in_viewer(action: &dyn Action, has_pages: bool) -> bool {
    let name = action.name();
    let any = action.as_any();
    let changes_text = name.starts_with("document::")
        || any.is::<Save>()
        || any.is::<SaveAs>()
        || any.is::<Replace>()
        || any.is::<ChangeLanguage>()
        || any.is::<ToggleLineNumbers>()
        || any.is::<ToggleWordWrap>()
        || any.is::<ToggleWhitespace>()
        || any.is::<ToggleIndentGuides>()
        || any.is::<ToggleMinimap>()
        || any.is::<ToggleHeaders>()
        || any.is::<TogglePathBar>()
        || any.is::<ChangeIndentation>()
        || any.is::<EditWithAi>()
        || any.is::<FixProblem>()
        || any.is::<ShowChanges>()
        || any.is::<NextChange>()
        || any.is::<PreviousChange>()
        || any.is::<UndoGitChange>()
        || any.is::<FoldBlock>()
        || any.is::<UnfoldBlock>()
        || any.is::<FoldAll>()
        || any.is::<UnfoldAll>()
        || any.is::<OpenPreview>()
        || any.is::<RunInTerminal>();
    let on_pages = [Find.name(), FindNext.name(), FindPrevious.name(), GoToLine.name()];
    match name.strip_prefix("editor::") {
        Some(name) => has_pages && matches!(name, "Copy" | "SelectAll"),
        None => !changes_text && (has_pages || !on_pages.contains(&name)),
    }
}
