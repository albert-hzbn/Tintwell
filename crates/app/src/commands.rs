//! Every command that has a menu entry, with its shortcut. The menu bar, the right-click menus, the
//! command palette and the key bindings all come from this one table, so they cannot disagree.

use editor::{Editor, Side};
use gpui::{Action, App, SharedString, actions};
use text::Change;

use crate::{
    editor_view::{Copy, Cut, Outdent, Paste, Redo, SelectAll, Undo},
    shortcuts,
};

actions!(
    workspace,
    [
        NewFile,
        NewWindow,
        OpenFile,
        OpenFolder,
        OpenRecent,
        Save,
        SaveAs,
        SaveAll,
        Revert,
        CopyPath,
        CopyRelativePath,
        ShowInTree,
        RevealFile,
        CloseTab,
        CloseAllTabs,
        CloseOtherTabs,
        CloseTabsToTheRight,
        CloseTabsToTheLeft,
        CloseSavedTabs,
        ReopenClosedTab,
        Quit,
        Find,
        Replace,
        FindNext,
        FindPrevious,
        CommandPalette,
        GoToFile,
        GoToLine,
        NextProblem,
        PreviousProblem,
        ShowChanges,
        ChangedFiles,
        NextChange,
        PreviousChange,
        UndoGitChange,
        ShowRepository,
        FoldBlock,
        UnfoldBlock,
        FoldAll,
        UnfoldAll,
        NextTab,
        PreviousTab,
        ChangeLanguage,
        ChangeIndentation,
        ChooseTheme,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ToggleFullScreen,
        ToggleFileTree,
        ShowExtensions,
        OpenPreview,
        NewFromExtension,
        MinimizeWindow,
        MaximizeWindow,
        ToggleLineNumbers,
        ToggleWordWrap,
        ToggleStatusBar,
        ToggleHiddenFiles,
        ToggleWhitespace,
        ToggleIndentGuides,
        ToggleMinimap,
        ToggleHeaders,
        TogglePathBar,
        ToggleTreeSide,
        ToggleZen,
        ToggleAutoSave,
        FindInFiles,
        KeyboardShortcuts,
        ChangeShortcut,
        OpenShortcutsFile,
        About,
        ToggleTerminal,
        NewTerminal,
        NextTerminal,
        ClearTerminal,
        CloseTerminal,
        CloseOtherTerminals,
        CloseAllTerminals,
        RunInTerminal,
        ConnectToHost,
        BrowseHost,
        DownloadFile,
        AddHost,
        EditHosts,
        Disconnect,
        ToggleAssistant,
        NewChat,
        EditWithAi,
        ExplainSelection,
        FixProblem,
        KeepAiEdit,
        UndoAiEdit,
        StopAnswer,
        ChooseModel,
        OpenAiSettings,
        ShowSettings,
        SplitRight,
        SplitDown,
        NextPane,
        ClosePane,
    ]
);

actions!(
    document,
    [
        ToggleLineComment,
        ToggleBlockComment,
        IndentLines,
        TrimTrailingWhitespace,
        UpperCase,
        LowerCase,
        TitleCase,
        SortLines,
        SortLinesDescending,
        RemoveDuplicateLines,
        IndentWithSpaces,
        IndentWithTabs,
        SwitchLineBreaks,
        DeleteLine,
        JoinLines,
        InsertLineBelow,
        InsertLineAbove,
        ExpandSelection,
        ShrinkSelection,
        SelectLine,
        CopyLineUp,
        CopyLineDown,
        MoveLineUp,
        MoveLineDown,
        DuplicateSelection,
        AddCursorAbove,
        AddCursorBelow,
        AddCursorsToLineEnds,
        SelectNextMatch,
        SelectAllMatches,
        GoToBracket,
    ]
);

/// Where a shortcut works. The terminal keeps every key that programs in it may need.
const ANYWHERE: &str = "Workspace";
pub(crate) const OUTSIDE_TERMINAL: &str = "Workspace && !Terminal";
const IN_TEXT: &str = "Editor";
const IN_DOCUMENT: &str = "Editor && !single";

pub enum Entry {
    Command { name: &'static str, keys: SharedString, context: &'static str, action: Box<dyn Action> },
    Separator,
}

pub struct Menu {
    pub name: &'static str,
    /// Opens the menu.
    pub keys: &'static str,
    pub entries: Vec<Entry>,
}

/// Picks the shortcut for the system this was built for.
fn keys(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") { mac } else { other }
}

/// How the shortcut of a command is written.
pub fn shortcut_of(action: &dyn Action) -> Option<String> {
    let entries = menus().into_iter().flat_map(|menu| menu.entries);
    entries.into_iter().find_map(|entry| match entry {
        Entry::Command { keys, action: other, .. } if other.partial_eq(action) => Some(shortcut_text(&keys)),
        _ => None,
    })
}

macro_rules! entries {
    ($($context:ident { $($name:literal, $keys:expr => $action:expr;)* })*) => {
        vec![$($(Entry::Command {
            name: $name, keys: $keys.into(), context: $context, action: Box::new($action),
        },)* Entry::Separator,)*]
    };
}

/// The menus with the shortcuts that the user chose.
pub fn menus() -> Vec<Menu> {
    let mut menus = default_menus();
    menus.iter_mut().for_each(|menu| shortcuts::change(menu.name, &mut menu.entries));
    menus
}

pub(crate) fn default_menus() -> Vec<Menu> {
    let mut menus = vec![
        Menu {
            name: "File",
            keys: "alt-f",
            entries: entries! {
                OUTSIDE_TERMINAL {
                    "New File", "secondary-n" => NewFile;
                    "New from Extension…", "secondary-k secondary-n" => NewFromExtension;
                    "New Window", "secondary-shift-n" => NewWindow;
                }
                OUTSIDE_TERMINAL {
                    "Open File…", "secondary-o" => OpenFile;
                    "Open Folder…", "secondary-k secondary-o" => OpenFolder;
                    "Open Recent…", keys("ctrl-r", "ctrl-r") => OpenRecent;
                }
                OUTSIDE_TERMINAL {
                    "Save", "secondary-s" => Save;
                    "Save As…", "secondary-shift-s" => SaveAs;
                    "Save All", keys("cmd-alt-s", "ctrl-k s") => SaveAll;
                    "Auto Save", "secondary-k f" => ToggleAutoSave;
                    "Revert File", "secondary-k u" => Revert;
                }
                OUTSIDE_TERMINAL {
                    "Copy Path", "secondary-k p" => CopyPath;
                    "Copy Relative Path", "secondary-k shift-p" => CopyRelativePath;
                    "Show in File Tree", "secondary-k l" => ShowInTree;
                    "Show in File Manager", "secondary-k r" => RevealFile;
                }
                OUTSIDE_TERMINAL {
                    "Close Tab", "secondary-w" => CloseTab;
                    "Close Other Tabs", "secondary-k t" => CloseOtherTabs;
                    "Close Tabs to the Right", "secondary-k right" => CloseTabsToTheRight;
                    "Close Tabs to the Left", "secondary-k left" => CloseTabsToTheLeft;
                    "Close Saved Tabs", "secondary-k w" => CloseSavedTabs;
                    "Close All Tabs", "secondary-k secondary-w" => CloseAllTabs;
                    "Reopen Closed Tab", "secondary-shift-t" => ReopenClosedTab;
                }
                ANYWHERE {
                    "Settings…", "secondary-," => ShowSettings;
                }
                OUTSIDE_TERMINAL {
                    "Exit", "secondary-q" => Quit;
                }
            },
        },
        Menu {
            name: "Edit",
            keys: "alt-e",
            entries: entries! {
                IN_TEXT {
                    "Undo", "secondary-z" => Undo;
                    "Redo", "secondary-shift-z" => Redo;
                }
                IN_TEXT {
                    "Cut", "secondary-x" => Cut;
                    "Copy", "secondary-c" => Copy;
                    "Paste", "secondary-v" => Paste;
                }
                OUTSIDE_TERMINAL {
                    "Find", "secondary-f" => Find;
                    "Replace", keys("cmd-alt-f", "ctrl-h") => Replace;
                    "Find Next", "f3" => FindNext;
                    "Find Previous", "shift-f3" => FindPrevious;
                }
                ANYWHERE {
                    "Find in Files", "secondary-shift-f" => FindInFiles;
                }
                IN_DOCUMENT {
                    "Toggle Line Comment", "secondary-/" => ToggleLineComment;
                    "Toggle Block Comment", keys("alt-shift-a", "ctrl-shift-a") => ToggleBlockComment;
                }
                IN_DOCUMENT {
                    "Indent Lines", "secondary-]" => IndentLines;
                    "Outdent Lines", "secondary-[" => Outdent;
                    "Delete Line", "secondary-shift-k" => DeleteLine;
                    "Join Lines", "secondary-shift-j" => JoinLines;
                    "Insert Line Below", "secondary-enter" => InsertLineBelow;
                    "Insert Line Above", "secondary-shift-enter" => InsertLineAbove;
                }
                IN_DOCUMENT {
                    "Upper Case", "secondary-k secondary-u" => UpperCase;
                    "Lower Case", "secondary-k secondary-l" => LowerCase;
                    "Title Case", "secondary-k c" => TitleCase;
                }
                IN_DOCUMENT {
                    "Sort Lines", "secondary-k a" => SortLines;
                    "Sort Lines Descending", "secondary-k d" => SortLinesDescending;
                    "Remove Duplicate Lines", "secondary-k q" => RemoveDuplicateLines;
                }
                IN_DOCUMENT {
                    "Trim Trailing Whitespace", "secondary-k secondary-x" => TrimTrailingWhitespace;
                    "Indent with Spaces", "secondary-k i" => IndentWithSpaces;
                    "Indent with Tabs", "secondary-k shift-i" => IndentWithTabs;
                    "Switch Line Breaks (LF or CRLF)", "secondary-k j" => SwitchLineBreaks;
                }
            },
        },
        Menu {
            name: "Selection",
            keys: "alt-s",
            entries: entries! {
                IN_TEXT {
                    "Select All", "secondary-a" => SelectAll;
                }
                IN_DOCUMENT {
                    "Select Line", "secondary-l" => SelectLine;
                    "Expand Selection", keys("ctrl-shift-right", "shift-alt-right") => ExpandSelection;
                    "Shrink Selection", keys("ctrl-shift-left", "shift-alt-left") => ShrinkSelection;
                }
                IN_DOCUMENT {
                    "Copy Line Up", keys("alt-shift-up", "ctrl-shift-alt-up") => CopyLineUp;
                    "Copy Line Down", keys("alt-shift-down", "ctrl-shift-alt-down") => CopyLineDown;
                    "Move Line Up", "alt-up" => MoveLineUp;
                    "Move Line Down", "alt-down" => MoveLineDown;
                    "Duplicate Selection", "secondary-shift-d" => DuplicateSelection;
                }
                IN_DOCUMENT {
                    "Add Cursor Above", keys("cmd-alt-up", "ctrl-shift-up") => AddCursorAbove;
                    "Add Cursor Below", keys("cmd-alt-down", "ctrl-shift-down") => AddCursorBelow;
                    "Add Cursors to Line Ends", "shift-alt-i" => AddCursorsToLineEnds;
                    "Add Next Occurrence", "secondary-d" => SelectNextMatch;
                    "Select All Occurrences", "secondary-shift-l" => SelectAllMatches;
                }
            },
        },
        Menu {
            name: "View",
            keys: "alt-v",
            entries: entries! {
                ANYWHERE {
                    "Command Palette…", "secondary-shift-p" => CommandPalette;
                    "File Tree", "secondary-shift-e" => ToggleFileTree;
                    "Extensions…", "secondary-shift-x" => ShowExtensions;
                }
                OUTSIDE_TERMINAL {
                    "Open Preview", "secondary-shift-v" => OpenPreview;
                }
                ANYWHERE {
                    "Zoom In", "secondary-=" => ZoomIn;
                    "Zoom Out", "secondary--" => ZoomOut;
                    "Reset Zoom", "secondary-0" => ZoomReset;
                    "Full Screen", keys("ctrl-cmd-f", "f11") => ToggleFullScreen;
                }
                OUTSIDE_TERMINAL {
                    "Zen Mode", "secondary-k z" => ToggleZen;
                }
                OUTSIDE_TERMINAL {
                    "Split Right", "secondary-\\" => SplitRight;
                    "Split Down", "secondary-k secondary-\\" => SplitDown;
                    "Next Split", "f6" => NextPane;
                    "Close Split", "secondary-k x" => ClosePane;
                }
                OUTSIDE_TERMINAL {
                    "Minimize Window", "secondary-k down" => MinimizeWindow;
                    "Maximize or Restore Window", "secondary-k up" => MaximizeWindow;
                }
                OUTSIDE_TERMINAL {
                    "Word Wrap", "alt-z" => ToggleWordWrap;
                    "Hidden Files", "secondary-k h" => ToggleHiddenFiles;
                    "Line Numbers", "secondary-k n" => ToggleLineNumbers;
                    "Whitespace", "secondary-k v" => ToggleWhitespace;
                    "Indent Guides", "secondary-k g" => ToggleIndentGuides;
                    "Minimap", "secondary-k shift-m" => ToggleMinimap;
                    "Block Headers", "secondary-k shift-h" => ToggleHeaders;
                    "Path Above the Text", "secondary-k shift-b" => TogglePathBar;
                    "Status Bar", "secondary-k b" => ToggleStatusBar;
                    "File Tree on the Right", "secondary-k shift-e" => ToggleTreeSide;
                }
                OUTSIDE_TERMINAL {
                    "Fold", keys("cmd-alt-[", "ctrl-shift-[") => FoldBlock;
                    "Unfold", keys("cmd-alt-]", "ctrl-shift-]") => UnfoldBlock;
                    "Fold All", "secondary-k secondary-0" => FoldAll;
                    "Unfold All", "secondary-k secondary-j" => UnfoldAll;
                }
                OUTSIDE_TERMINAL {
                    "Change Language…", "secondary-k m" => ChangeLanguage;
                    "Change Indentation…", "secondary-k shift-t" => ChangeIndentation;
                    "Color Theme…", "secondary-k secondary-t" => ChooseTheme;
                }
            },
        },
        Menu {
            name: "Go",
            keys: "alt-g",
            entries: entries! {
                OUTSIDE_TERMINAL {
                    "Go to File…", "secondary-p" => GoToFile;
                    "Go to Line…", "ctrl-g" => GoToLine;
                }
                IN_DOCUMENT {
                    "Go to Matching Bracket", "secondary-shift-\\" => GoToBracket;
                }
                OUTSIDE_TERMINAL {
                    "Next Problem", "f8" => NextProblem;
                    "Previous Problem", "shift-f8" => PreviousProblem;
                }
                ANYWHERE {
                    "Next Tab", "ctrl-pagedown" => NextTab;
                    "Previous Tab", "ctrl-pageup" => PreviousTab;
                }
            },
        },
        Menu {
            name: "Terminal",
            keys: "alt-t",
            entries: entries! {
                ANYWHERE {
                    "Show Terminal", "ctrl-`" => ToggleTerminal;
                    "New Terminal", "ctrl-shift-`" => NewTerminal;
                    "Next Terminal", keys("cmd-shift-]", "ctrl-shift-pagedown") => NextTerminal;
                }
                IN_DOCUMENT {
                    "Run Line or Selection", "secondary-k enter" => RunInTerminal;
                }
                ANYWHERE {
                    "Clear Terminal", "secondary-shift-backspace" => ClearTerminal;
                    "Close Terminal", "secondary-shift-w" => CloseTerminal;
                    "Close Other Terminals", "secondary-alt-w" => CloseOtherTerminals;
                    "Close All Terminals", "secondary-alt-x" => CloseAllTerminals;
                }
            },
        },
        Menu {
            name: "Git",
            keys: "alt-i",
            entries: entries! {
                ANYWHERE {
                    "Changed Files…", "secondary-shift-g" => ChangedFiles;
                }
                OUTSIDE_TERMINAL {
                    "Pull Requests and Issues", "secondary-k shift-r" => ShowRepository;
                    "Show Changes", "secondary-k shift-g" => ShowChanges;
                    "Next Change", "alt-f5" => NextChange;
                    "Previous Change", "shift-alt-f5" => PreviousChange;
                    "Undo Change at Cursor", "secondary-k secondary-r" => UndoGitChange;
                }
            },
        },
        Menu {
            name: "Remote",
            keys: "alt-r",
            entries: entries! {
                ANYWHERE {
                    "Connect to SSH Host…", "secondary-alt-o" => ConnectToHost;
                    "Browse Host…", "secondary-alt-b" => BrowseHost;
                    "Download from Host…", "secondary-alt-g" => DownloadFile;
                    "Disconnect", "secondary-alt-d" => Disconnect;
                }
                ANYWHERE {
                    "Add SSH Host", "secondary-alt-a" => AddHost;
                    "Edit SSH Hosts", "secondary-alt-h" => EditHosts;
                }
            },
        },
        Menu {
            name: "AI",
            keys: "alt-a",
            entries: entries! {
                ANYWHERE {
                    "Ask AI", "secondary-alt-i" => ToggleAssistant;
                    "New Chat", "secondary-alt-n" => NewChat;
                }
                IN_DOCUMENT {
                    "Edit with AI…", "secondary-i" => EditWithAi;
                    "Explain", "secondary-k e" => ExplainSelection;
                    "Fix Problem at Cursor", "secondary-." => FixProblem;
                }
                ANYWHERE {
                    "Keep AI Edit", "secondary-alt-y" => KeepAiEdit;
                    "Undo AI Edit", "secondary-alt-z" => UndoAiEdit;
                    "Stop AI", "secondary-alt-." => StopAnswer;
                }
                ANYWHERE {
                    "Choose Model…", "secondary-alt-m" => ChooseModel;
                    "AI Settings", "secondary-alt-," => OpenAiSettings;
                }
            },
        },
        Menu {
            name: "Help",
            keys: "alt-h",
            entries: entries! {
                OUTSIDE_TERMINAL {
                    "Keyboard Shortcuts…", "secondary-k secondary-s" => KeyboardShortcuts;
                    "Change Shortcut…", "secondary-k shift-s" => ChangeShortcut;
                    "Shortcuts as a File", "secondary-k shift-f" => OpenShortcutsFile;
                    "About", "secondary-k secondary-a" => About;
                }
            },
        },
    ];
    for menu in &mut menus {
        menu.entries.pop(); // The separator after the last group.
    }
    menus
}

pub fn bind_keys(cx: &mut App) {
    // Second shortcuts come first, because menus show the binding that was added last. They go away with the
    // usual one if the user chose another.
    let mut second = |keys: &str, action: Box<dyn Action>, context: &str| {
        if shortcuts::is_usual(keys, action.as_ref()) {
            crate::bind(cx, keys, action, context);
        }
    };
    second("f1", Box::new(CommandPalette), OUTSIDE_TERMINAL);
    second("secondary-b", Box::new(ToggleFileTree), OUTSIDE_TERMINAL);
    second("ctrl-tab", Box::new(NextTab), ANYWHERE);
    second("ctrl-shift-tab", Box::new(PreviousTab), ANYWHERE);
    second("secondary-+", Box::new(ZoomIn), ANYWHERE);
    // The keys of the number pad have names on Linux.
    second("secondary-add", Box::new(ZoomIn), ANYWHERE);
    second("secondary-subtract", Box::new(ZoomOut), ANYWHERE);
    if !cfg!(target_os = "macos") {
        second("ctrl-f4", Box::new(CloseTab), OUTSIDE_TERMINAL);
        second("ctrl-alt-up", Box::new(AddCursorAbove), IN_DOCUMENT);
        second("ctrl-alt-down", Box::new(AddCursorBelow), IN_DOCUMENT);
    }
    crate::bind(cx, "secondary-shift-c", Box::new(Copy), "Terminal");
    crate::bind(cx, "secondary-shift-v", Box::new(Paste), "Terminal");
    crate::bind(cx, "shift-insert", Box::new(Paste), "Terminal");
    crate::bind(cx, "ctrl-insert", Box::new(Copy), "Terminal");
    if cfg!(target_os = "macos") {
        crate::bind(cx, "cmd-c", Box::new(Copy), "Terminal");
        crate::bind(cx, "cmd-v", Box::new(Paste), "Terminal");
    }
    for entry in menus().into_iter().flat_map(|m| m.entries) {
        if let Entry::Command { keys, context, action, .. } = entry
            && !keys.is_empty()
        {
            crate::bind(cx, &keys, action, context);
        }
    }
}

/// The shortcut as people write it, such as "Ctrl+K Ctrl+S".
pub fn shortcut_text(keys: &str) -> String {
    if keys.is_empty() {
        return String::new();
    }
    let mac = cfg!(target_os = "macos");
    let one = |chord: &str| {
        // A trailing "--" is Ctrl and the minus key.
        let (modifiers, key) = match chord.strip_suffix("--") {
            Some(modifiers) => (modifiers, "-"),
            None => chord.rsplit_once('-').unwrap_or(("", chord)),
        };
        let mut text = String::new();
        for modifier in modifiers.split('-').filter(|m| !m.is_empty()) {
            text += match (modifier, mac) {
                ("secondary" | "cmd", true) => "⌘",
                ("ctrl", true) => "⌃",
                ("alt", true) => "⌥",
                ("shift", true) => "⇧",
                ("secondary" | "ctrl", false) => "Ctrl+",
                ("alt", false) => "Alt+",
                ("shift", false) => "Shift+",
                ("cmd", false) => "Super+",
                _ => modifier,
            };
        }
        text + &match key {
            "up" => "↑".into(),
            "down" => "↓".into(),
            "left" => "←".into(),
            "right" => "→".into(),
            "pageup" => "PageUp".into(),
            "pagedown" => "PageDown".into(),
            key => {
                let mut letters = key.chars();
                letters.next().map(|first| first.to_uppercase().to_string()).unwrap_or_default()
                    + letters.as_str()
            }
        }
    };
    keys.split(' ').map(one).collect::<Vec<_>>().join(" ")
}

pub type DocumentCommand = fn(&mut Editor) -> Vec<Change>;

/// Commands on the text of the active tab that need nothing but the text.
macro_rules! document_commands {
    ($($action:ident => $command:expr;)*) => {
        /// Calls the macro with every document command, to register the handlers.
        macro_rules! for_each_document_command {
            ($handler:ident) => { $($handler!($action);)* };
        }
        $(impl DocumentAction for $action {
            const COMMAND: DocumentCommand = $command;
        })*
    };
}

pub trait DocumentAction {
    const COMMAND: DocumentCommand;
}

fn moved(_: ()) -> Vec<Change> {
    vec![]
}

document_commands! {
    IndentLines => Editor::indent_lines;
    TrimTrailingWhitespace => Editor::trim_trailing_whitespace;
    UpperCase => |e| e.transform(str::to_uppercase);
    LowerCase => |e| e.transform(str::to_lowercase);
    TitleCase => |e| e.transform(editor::title_case);
    SortLines => |e| e.sort_lines(false);
    SortLinesDescending => |e| e.sort_lines(true);
    RemoveDuplicateLines => Editor::remove_duplicate_lines;
    IndentWithSpaces => |e| e.convert_indentation(false);
    IndentWithTabs => |e| e.convert_indentation(true);
    SwitchLineBreaks => Editor::switch_line_breaks;
    DeleteLine => Editor::delete_lines;
    JoinLines => Editor::join_lines;
    InsertLineBelow => |e| e.insert_line(Side::Below);
    InsertLineAbove => |e| e.insert_line(Side::Above);
    CopyLineUp => |e| e.copy_lines(Side::Above);
    CopyLineDown => |e| e.copy_lines(Side::Below);
    MoveLineUp => |e| e.move_lines(Side::Above);
    MoveLineDown => |e| e.move_lines(Side::Below);
    DuplicateSelection => Editor::duplicate_selection;
    ExpandSelection => |e| { e.expand_selection(); moved(()) };
    ShrinkSelection => |e| { e.shrink_selection(); moved(()) };
    SelectLine => |e| { e.select_lines(); moved(()) };
    AddCursorAbove => |e| { e.add_cursor(editor::Motion::Up(1)); moved(()) };
    AddCursorBelow => |e| { e.add_cursor(editor::Motion::Down(1)); moved(()) };
    AddCursorsToLineEnds => |e| { e.split_into_lines(); moved(()) };
    SelectNextMatch => |e| { e.select_next_match(); moved(()) };
    SelectAllMatches => |e| { e.select_all_matches(); moved(()) };
    GoToBracket => |e| { e.go_to_bracket(); moved(()) };
}
pub(crate) use for_each_document_command;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn every_command_has_its_own_shortcut() {
        let mut seen: HashMap<gpui::SharedString, &str> = HashMap::new();
        for menu in menus() {
            seen.insert(menu.keys.into(), menu.name);
        }
        for entry in menus().into_iter().flat_map(|m| m.entries) {
            let Entry::Command { name, keys, .. } = entry else { continue };
            assert!(!keys.is_empty(), "{name} has no shortcut");
            assert_eq!(seen.insert(keys.clone(), name), None, "{keys} is used twice, also for {name}");
        }
        // The start of a two-step shortcut must not do anything by itself.
        let starts: Vec<_> = seen.keys().filter_map(|k| k.split_once(' ')).map(|(first, _)| first).collect();
        assert!(starts.iter().all(|s| !seen.contains_key(*s)));
    }

    #[test]
    fn shortcuts_read_well() {
        if cfg!(target_os = "macos") {
            return;
        }
        assert_eq!(shortcut_text("secondary-k secondary-s"), "Ctrl+K Ctrl+S");
        assert_eq!(shortcut_text("secondary--"), "Ctrl+-");
        assert_eq!(shortcut_text("shift-f3"), "Shift+F3");
        assert_eq!(shortcut_text("ctrl-shift-alt-up"), "Ctrl+Shift+Alt+↑");
    }
}
