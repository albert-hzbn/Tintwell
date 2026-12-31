# How it works

```
 crates/text ── crates/editor ──┐                      extensions/* (programs of their own)
 crates/syntax ─────────────────┼── crates/app            │  use crates/extension to talk to the editor,
 crates/ai ─────────────────────┤      │                  │  and crates/space, atomforge, markdown …
 crates/extension ──────────────┘      └── stdin/stdout ──┘
                                crates/testing drives the window of crates/app in all tests
```

What is on the left knows nothing of what is on the right. Only `crates/app` and `crates/testing` use GPUI, the
library that draws the window. [modules.md](modules.md) has every file.

## The crates

- **`crates/text`** keeps a text and a log of all its edits, each with an author. So one step can be undone while
  later ones stay, and a model can work in an overlay, a copy whose edits are taken over at once. A `Snapshot` is cheap,
  does not change, and can go to other threads.
- **`crates/editor`** has cursors and commands on a text. It knows nothing about the screen.
- **`crates/syntax`** finds out which kind of thing each piece of a text is (`Kind`); themes give it a color.
- **`crates/ai`** talks to models: Claude, and everything that speaks OpenAI's protocol.
- **`crates/extension`** has both sides of the protocol for extensions. The editor uses `Store` (which there are) and
  `Process` (one that runs), and extensions use `serve`.
- **`crates/space`** draws things in space without a graphics card, and **`crates/atomforge`** reads atomic structures.
- **`crates/markdown`** takes Markdown apart for notebooks and for what people write on GitHub.
- **`crates/calculation`** has what the forms for VASP and Quantum ESPRESSO share: what a crystal needs, k-points, and pictures.
- **`crates/app`** is the window.
- **`crates/testing`** is for tests only, see [testing.md](testing.md).

## The window

`Workspace` in `crates/app/src/workspace.rs` is the root. It owns the tabs and everything around them, and its
files in `crates/app/src/workspace/` have one topic each: `tabs`, `split`, `opening`, `saving`, `closing`, `remote`,
`extensions`, `assistant` and so on. A tab always has an `EditorView`. If an extension shows the file, the tab has a
`Viewer` in front of it, which can hold a form, a notebook, a page with lists and buttons, or a whole program.

- **GPUI's part for Linux** is a changed copy in `vendor/gpui_platform_linux`, so that the clipboard does not hold up the
  window. Its `CHANGES.md` says what is different and what to do with a new version of GPUI.
- **Commands** are GPUI actions. One table in `crates/app/src/commands.rs` has each with its menu, name and shortcut. The
  menus, the palette and the key bindings come from it. `crates/app/src/workspace/actions.rs` connects them to functions, and says
  which can be used now. `crates/app/src/shortcuts.rs` puts the shortcuts that the user chose into that table.
- **Views** such as the tree, the settings dialog and the lists send events, and `Workspace` acts on them. They do not
  know `Workspace`.
- **Settings** are a value, `Settings`. Everything that changes them goes through `Workspace::change_settings`, which applies
  the new ones and writes only what differs from before.
- **Unsaved texts** are written into a folder that the window locks, by `crates/app/src/workspace/recovery.rs`. A folder that nobody
  locks is from a crash.

## A key press

1. GPUI finds the action for the key in the part of the window that has the focus, or gives the letter to
   `crates/app/src/editor_view/typing.rs`.
2. `Editor` changes the text, and `EditorView` asks to be drawn.
3. `crates/app/src/editor_view/element.rs` lays out the lines that are on screen, and only those.
   Folded lines are left out: `crates/app/src/editor_view/folds.rs` knows which, and what is counted in rows and not in lines.
4. Colors for the new text come from a background thread. Until then the old ones move along.

## A file for an extension

1. `Store` looks in the manifests (`extension.json`) for one that opens such files. If it is only on offer, a notice offers to add it.
2. `Workspace` starts its program, or takes the one that runs, and sends `Ask::Open`.
3. The answer says what it is: pages, a picture, a video, a thing in space, a form or a notebook. `Viewer` then
   asks for what is on screen, and never waits: until an answer is there, it shows what it had.
4. With the last such tab, the program ends. If it crashes, its tabs say so, and nothing else happens.

An extension can only answer. It gets a few environment variables and no settings, but it is a program with all rights of
the user.

## What Git says

`crates/app/src/git.rs` asks the system's `git`, always in the background and without letting the repository run programs of its own.
`crates/app/src/workspace/git.rs` asks again after saving, when the window or tree is used again, and when a command in the terminal has touched the repository.
A text gets its last commit with `set_committed`, and `crates/app/src/editor_view/changes.rs` compares it with what is typed. A tab
with changes is a `Place::Changes`: a text made of both, which is read-only and never saved.

## A file on a host

Everything goes through the system's `ssh`, so its configuration, keys and agent count. The host needs only a POSIX shell.

- `Connection` in `crates/app/src/ssh.rs` is a login that stays open. A terminal makes it in a
  process that ignores the end of the terminal, which would otherwise end the way through a jump host. `RemoteFile` in `crates/app/src/ssh/files.rs` reads and saves.
- A shell stays on the host for reading (`crates/app/src/ssh/session.rs`). If it is busy or silent, a new command does the work.
  Saving always uses a new command, so that it is clear whether it worked.
- Files that an extension shows are copied here first, with those beside them that it asks for. Notebooks run on the
  host itself (`crates/app/src/kernel.rs`).
- Downloads (`crates/app/src/ssh/download.rs`) go to the disk piece by piece and get their name when they are whole. Folders
  arrive as an archive from the host's `tar`, whose names are checked before anything is written.
- Addresses on hosts are typed in `crates/app/src/workspace/address.rs`, for opening, saving and downloading alike.
- Hosts are in `ssh.json`, which `crates/app/src/hosts.rs` reads. Users edit the file; there is no dialog for it.

## Files of its own

`~/.local/share/tintwell` on Linux: `settings.json`, `ssh.json` (readable for the user only), `ai.json` and `extensions/` with those
that were added. Those on offer are in `extensions/` beside the program. Tests never use this folder.
