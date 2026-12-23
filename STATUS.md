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
- **Folders:** a file tree for a folder here or on an SSH host. It is read again when the window gets the
  focus (local folders), when a folder in it is opened, and with its ↻ button. Creating, renaming and
  deleting files is not possible in it yet.
- **Themes:** the 19 color themes of VS Code and this editor's own, with a preview while choosing. Code is
  colored by 20 kinds of text, so details can differ from VS Code, which has finer rules.
- **Closing with unsaved changes:** one question lists all files concerned. Save All, Don't Save and
  Cancel work by keyboard too, and clicking a file goes to it.
- **Terminal:** several shells, colors, scrollback, selection, links with Ctrl+click.
- **AI, local and hosted:** a chat panel and edits in the text with Keep and Undo. Tried with a real model
  in LM Studio. Claude and OpenAI-compatible services were only tried against imitations of their servers.
- **SSH:** files, folders, file lists and terminals on another computer, with the system's `ssh`. Whatever a
  login asks for (password, one-time code, captcha text, new host) appears in the terminal. Tried with a
  real OpenSSH server using keys, a new host, a slow jump host and an interrupted network; the other questions only with an imitation of `ssh`.
- **Saved SSH hosts:** a JSON file with name, address, user, port, key, jump host, folder and, if wanted, a
  password. Passwords were tried with the real `ssh` against a test server, with both kinds of password login,
  a wrong password, and a jump host, which did not get the password.
- **Extensions:** the editor's own. They are added and removed in a list, run as separate native programs only
  while a file needs them, and can crash without harm. VS Code extensions are not supported any more.
- **PDF Reader,** the first extension: drawing, zoom, search, selection, copying, passwords, files on SSH hosts.
  244 pages of 10 files were compared with Poppler's drawing by a program: brightness differed by less than 1%
  on average on every page. A page takes 10 to 30 ms. The first page of a 198-page file shows after about 0.3 s, and
  reading all of its text for a search takes about 2 s, once.

## Other systems

GitHub's CI builds the editor on macOS and runs the tests of the text core, AI, SSH, dialogs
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
| Memory, 100 lines | 100 MB | 741 MB |
| Memory, 50,000 lines | 104 MB | 967 MB |
| Memory, 100 MB | 216 MB | 834 MB |
| Work of the main thread per typed letter, 50,000 lines | median 0.4 ms, 99% 1.3 ms | median 13.0 ms, 99% 40.7 ms |

What to keep in mind:

- These numbers are from before this editor had syntax highlighting. Later it took 108 MB with a small text, and
  141 MB with a 198-page PDF, of which 11 MB are the PDF Reader. With VS Code's extension host it was 196 MB.
- VS Code does much more: Git, search across files, a settings page, a marketplace. Part of the
  difference is work that this editor does not do yet, and it will get slower as that is added.
- VS Code runs its extension host even without extensions.
- The typing row compares different measurements: here key, text, layout and drawing commands in a test
  without a display; there everything the main thread did within 60 ms of a key, in a real window. The
  time until the screen shows a letter was not measured for this editor. VS Code finished its frame a
  median of 9.8 ms after the key, which includes waiting for the screen.

## Phase 0 of the plan

| Spike | State |
|---|---|
| Extension host | Passed on Linux, then removed: it needed Node and doubled the memory |
| GPUI editor surface | Passed on Linux in automated tests. Not tried on Windows, macOS or X11, or with a real input method |
| Agent overlay | Text part done and tested. Live diagnostics inside an overlay are not |
| Webview | Not started |
| Baseline benchmarks | Done for starting, memory and large files, as above |

## Known gaps

- No search across files, Git, word wrap or settings page.
- Grammars and themes are built in; extensions cannot bring more. No file icon themes.
- Extensions can only show files as pages. They cannot add commands, languages or problems yet, and nothing checks
  or confines them. Checking JSON for mistakes went away with VS Code's extension host, so Next Problem
  and Fix Problem have nothing to work on until the editor speaks to language servers itself.
- PDF: links, forms, notes and outlines do nothing. Scanned pages have no text to find.
- SSH: captchas made of pictures need a link to a browser. Hosts whose
  shell offers only a menu can be used in the terminal, but not for files.
- AI: models cannot use tools or change several places at once, and chats are lost on exit.
- A change typed with several cursors takes several undos.
