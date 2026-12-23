# Status

Last checked 2026-12-23, on one Linux laptop (8 cores, 7.5 GB memory, Intel graphics, GNOME on Wayland).

## What works

- **Editing:** tabs, several cursors, line commands, comments, find and replace with regular
  expressions, undo and redo, zoom, input methods, emoji and CJK text. Default keys follow VS Code.
- **Menus:** File, Edit, Selection, View, Go, Terminal, Remote, AI and Help, plus a right-click menu and a
  command palette. Every entry has a shortcut, and a test checks that each one runs its command.
- **Window:** minimize, maximize and close buttons, moving and resizing where the desktop leaves them to
  the program. The buttons were seen in pictures; minimizing and maximizing were not tried by a test.
- **Saving:** atomic; keeps permissions, symbolic links, byte order marks and line endings. Asks before
  overwriting a file that another program changed.
- **Colors for 79 languages,** recognized by file name or a script's first line, or chosen by
  clicking the language in the status bar. Work happens beside typing, and only up to what is on screen.
  Files over 20 MB or 300,000 lines stay plain, like in VS Code, and so do lines over 5,000 characters.
- **Closing with unsaved changes:** one question lists all files concerned. Save All, Don't Save and
  Cancel work by keyboard too, and clicking a file goes to it.
- **Terminal:** several shells, colors, scrollback, selection, links with Ctrl+click.
- **AI, local and hosted:** a chat panel and edits in the text with Keep and Undo. Tried with a real model
  in LM Studio. Claude and OpenAI-compatible services were only tried against imitations of their servers.
- **SSH:** files, file lists and terminals on another computer, with the system's `ssh`. Whatever a
  login asks for (password, one-time code, captcha text, new host) appears in the terminal. Tried with a
  real OpenSSH server using keys and a new host; the other questions only with an imitation of `ssh`.
- **VS Code extensions:** VS Code 1.151.1's own extension host runs unpacked extensions in a separate
  process. The window shows their diagnostics and messages and applies their edits. Commands, hovers and
  completions work through the Rust API but have no user interface yet.

## Other systems

GitHub's CI builds the editor on macOS and runs the tests of the text core, extensions, AI, SSH, dialogs
and shortcuts there. The other window tests run only on Linux, and nobody has used the editor on macOS.
On Windows only the text core and editing commands are built and tested; the window does not build there yet.

## Compared with VS Code

VS Code 1.147.0 without extensions, in a temporary profile, against the `dist` build. Median (range) of 7
starts with warm caches, opening a plain text file. Repeat with `node tools/bench/compare.mjs`.

| What | This editor | VS Code |
|---|---|---|
| Text visible, 100 lines | 166 ms (136 to 203) | 2143 ms (2107 to 2462) |
| Text visible, 50,000 lines | 135 ms (121 to 149) | 2179 ms (2096 to 2381) |
| Text visible, 100 MB | 337 ms (282 to 807) | 3173 ms (2742 to 3504) |
| Memory, 100 lines | 100 MB, 196 MB with our extension host | 741 MB |
| Memory, 50,000 lines | 104 MB | 967 MB |
| Memory, 100 MB | 216 MB | 834 MB |
| Work of the main thread per typed letter, 50,000 lines | median 0.4 ms, 99% 1.3 ms | median 13.0 ms, 99% 40.7 ms |

What to keep in mind:

- These numbers are from before this editor had syntax highlighting.
- VS Code does much more: a file tree, Git, settings, a marketplace. Part of the
  difference is work that this editor does not do yet, and it will get slower as that is added.
- VS Code runs its extension host even without extensions. The row for 100 lines shows both ways.
- The typing row compares different measurements: here key, text, layout and drawing commands in a test
  without a display; there everything the main thread did within 60 ms of a key, in a real window. The
  time until the screen shows a letter was not measured for this editor. VS Code finished its frame a
  median of 9.8 ms after the key, which includes waiting for the screen.

## Phase 0 of the plan

| Spike | State |
|---|---|
| Extension host | Passed on Linux with VS Code's JSON extension and its language server. The plan names ESLint, which was not tried |
| GPUI editor surface | Passed on Linux in automated tests. Not tried on Windows, macOS or X11, or with a real input method |
| Agent overlay | Text part done and tested. Live diagnostics inside an overlay are not |
| Webview | Not started |
| Baseline benchmarks | Done for starting, memory and large files, as above |

## Known gaps

- No file tree, search across files, Git, word wrap, settings or themes.
- Colors come from fixed grammars and a fixed dark theme, not from extensions.
- Windows: the extension host connection needs named pipes; `crates/exthost` does not compile there.
- Extensions: no file watching, file search, webviews, output or status bar. Their storage is lost on
  exit. Glob patterns in document selectors are ignored. Unsupported calls fail and are counted.
- Extensions are not installed from a marketplace; they are loaded from folders. They run with the
  user's full permissions.
- SSH: extensions do not see remote files. Captchas made of pictures need a link to a browser. Hosts whose
  shell offers only a menu can be used in the terminal, but not for files.
- AI: models cannot use tools or change several places at once, and chats are lost on exit.
- A change typed with several cursors takes several undos.
- Messages to a hung extension host queue up without limit.
