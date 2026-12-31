//! What a right click offers, for each thing in the window that has such a menu.

use gpui::App;

use crate::{
    commands::{Entry, menus},
    editor_view::{Copy, Cut, Paste, SelectAll},
    shortcuts,
    tree::*,
};

/// What was clicked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Clicked {
    Text,
    /// A field with one line.
    Field,
    /// Pages, pictures and the like, which cannot be changed.
    Pages,
    Tab,
    /// The space beside the tabs.
    TabRow,
    Terminal,
    TerminalTab,
    Tree,
}

/// Where the shortcuts of the tree work.
const TREE: &str = "FileTree";
/// What the commands of the tree are among when shortcuts are changed.
pub(crate) const TREE_MENU: &str = "File Tree";

macro_rules! entries {
    ($($context:ident { $($name:literal, $keys:expr => $action:expr;)* })*) => {
        vec![$($(Entry::Command {
            name: $name, keys: $keys.into(), context: $context, action: Box::new($action),
        },)* Entry::Separator,)*]
    };
}

const TERMINAL: &str = "Terminal";

pub(crate) fn entries(clicked: Clicked) -> Vec<Entry> {
    let mut entries = match clicked {
        Clicked::Text => from_menus(&[
            &["Cut", "Copy", "Paste"],
            &["Undo", "Redo"],
            &["Select All", "Select All Occurrences", "Toggle Line Comment"],
            &["Find", "Replace"],
            &["Edit with AI…", "Explain", "Run Line or Selection"],
            &["Show Changes", "Undo Change at Cursor"],
            &["Word Wrap", "Open Preview", "Split Right"],
            &["Copy Path", "Copy Relative Path", "Show in File Manager"],
            &["Command Palette…"],
        ]),
        Clicked::Field => from_menus(&[&["Cut", "Copy", "Paste"], &["Select All"]]),
        Clicked::Pages => from_menus(&[
            &["Copy", "Select All"],
            &["Find"],
            &["Zoom In", "Zoom Out", "Reset Zoom"],
            &["Revert File", "Split Right"],
            &["Copy Path", "Copy Relative Path", "Show in File Manager"],
            &["Close Tab", "Command Palette…"],
        ]),
        Clicked::Tab => from_menus(&[
            &["Close Tab", "Close Other Tabs", "Close Tabs to the Right", "Close Tabs to the Left"],
            &["Close Saved Tabs", "Close All Tabs", "Reopen Closed Tab"],
            &["Save", "Save As…", "Revert File"],
            &["Copy Path", "Copy Relative Path"],
            &["Show in File Tree", "Show in File Manager"],
            &["Split Right", "Split Down"],
        ]),
        Clicked::TabRow => from_menus(&[
            &["New File", "Open File…"],
            &["Reopen Closed Tab", "Close Saved Tabs", "Close All Tabs"],
        ]),
        Clicked::Terminal => {
            let mut entries = entries! {
                TERMINAL {
                    "Copy", "secondary-shift-c" => Copy;
                    "Paste", "secondary-shift-v" => Paste;
                    "Select All", "" => SelectAll;
                }
            };
            entries.extend(from_menus(&[
                &["New Terminal", "Clear Terminal", "Close Terminal"],
                &["Command Palette…"],
            ]));
            entries
        }
        Clicked::TerminalTab => from_menus(&[
            &["New Terminal", "Clear Terminal"],
            &["Close Terminal", "Close Other Terminals", "Close All Terminals"],
        ]),
        Clicked::Tree => {
            let mut entries = default_tree_entries();
            shortcuts::change(TREE_MENU, &mut entries);
            entries.push(Entry::Separator);
            entries
        }
    };
    entries.pop(); // The separator after the last group.
    entries
}

/// What the tree offers, with the usual shortcuts.
pub(crate) fn default_tree_entries() -> Vec<Entry> {
    let mut entries = entries! {
        TREE {
            "New File…", "alt-n" => NewFileHere;
            "New Folder…", "alt-shift-n" => NewFolderHere;
        }
        TREE {
            "Open to the Side", "secondary-enter" => OpenBeside;
            "Show Changes", "alt-shift-g" => ShowEntryChanges;
            "Open in Terminal", "alt-shift-t" => OpenInTerminal;
            "Show in File Manager", "alt-shift-r" => RevealEntry;
            "Download…", "alt-shift-d" => DownloadEntry;
        }
        TREE {
            "Cut", "secondary-x" => Cut;
            "Copy", "secondary-c" => Copy;
            "Paste", "secondary-v" => Paste;
        }
        TREE {
            "Copy Path", "alt-shift-c" => CopyEntryPath;
            "Copy Relative Path", "secondary-alt-shift-c" => CopyEntryRelativePath;
        }
        TREE {
            "Rename…", "f2" => Rename;
            "Delete…", if cfg!(target_os = "macos") { "cmd-backspace" } else { "delete" } => DeleteEntry;
        }
        TREE {
            "Collapse All", "secondary-left" => CollapseAll;
            "Refresh", "f5" => Refresh;
        }
    };
    entries.pop(); // The separator after the last group.
    entries
}

/// Commands that the menu bar has too, by their names there, in groups.
fn from_menus(groups: &[&[&str]]) -> Vec<Entry> {
    let mut all: Vec<_> = menus().into_iter().flat_map(|m| m.entries).collect();
    let mut entries = vec![];
    for group in groups {
        for name in *group {
            let is_it = |e: &Entry| matches!(e, Entry::Command { name: n, .. } if n == name);
            let at = all.iter().position(is_it).unwrap_or_else(|| panic!("no command is called {name}"));
            entries.push(all.swap_remove(at));
        }
        entries.push(Entry::Separator);
    }
    entries
}

/// Binds the shortcuts of commands that only the tree has.
pub(crate) fn bind_tree_keys(cx: &mut App) {
    for entry in entries(Clicked::Tree) {
        if let Entry::Command { keys, context, action, .. } = entry
            && !keys.is_empty()
        {
            crate::bind(cx, &keys, action, context);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::Action;

    use super::*;
    use crate::commands::{CloseOtherTabs, CloseSavedTabs, CloseTabsToTheRight};

    fn offers(clicked: Clicked, action: &dyn Action) -> bool {
        let is_it = |e: &Entry| matches!(e, Entry::Command { action: a, .. } if a.partial_eq(action));
        entries(clicked).iter().any(is_it)
    }

    #[test]
    fn every_menu_names_commands_that_exist() {
        use Clicked::*;
        for clicked in [Text, Field, Pages, Tab, TabRow, Terminal, TerminalTab, Tree] {
            let entries = entries(clicked);
            assert!(entries.len() > 3, "{clicked:?}");
            assert!(matches!(entries.last(), Some(Entry::Command { .. })), "{clicked:?}");
        }
        assert!(offers(Tab, &CloseOtherTabs) && offers(Tab, &CloseTabsToTheRight));
        assert!(offers(Tab, &CloseSavedTabs) && offers(Terminal, &Paste) && offers(Tree, &Rename));
    }
}
