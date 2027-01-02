# Status

Last checked 2026-12-31, on one Linux laptop (8 cores, 7.5 GB memory, Intel graphics, GNOME on Wayland).

## What works

- **Editing:** tabs, several cursors, line commands, comments, find and replace with regular
  expressions, undo and redo, zoom, input methods, emoji and CJK text. Default keys follow VS Code.
- **Menus:** File, Edit, Selection, View, Go, Terminal, Remote, AI and Help, and a
  command palette. Every entry has a shortcut, and a test checks that each one runs its command.
- **Right-click menus** for texts, fields, tabs, the file tree, terminals and what extensions show. Several tabs or
  terminals can be closed at once.
- **Git:** marks beside changed lines, going between them and undoing them, a tab with old and new lines, letters in the file tree, the branch, and a
  list of changed files, all compared with the last commit. Tests use the real `git` 2.43, also for commits made in the editor's terminal, and for
  a repository that tries to run a program of its own. Pictures were looked at. It was not tried by hand in the real program. Measured on 31 December 2026 with a release build, all of it
  away from the window: this repository is read in 35 to 85 ms, 850 KB are compared in 18 ms, and 9 MB in up to 0.7 s, for which the editor waits for half a second.
- **Folding:** by indentation, with arrows, marks, shortcuts and commands for all blocks, also with wrapped lines and in the minimap. Tests cover
  the cursor, scrolling, clicks, undoing and what opens a block again. Finding 5,000 blocks in 1.3 MB takes 12 ms, folding them 16 ms, and each
  key after that 2 to 3 ms more (31 December 2026, release build). At most 5,000 blocks are folded.
- **After a crash:** unsaved texts come back, also new ones. Tests play the crash by copying what a window has kept; the real program was not killed for it.
- **Own shortcuts** for all commands of the menus and the file tree, from a list or in `keys.json`, with a message about what cannot work.
- **Shortcuts with Shift and a sign,** such as `Ctrl+Shift+[`, `Ctrl+Shift+\` and ``Ctrl+Shift+` ``: Linux reports the upper sign of the key, so the last two
  did nothing on American keyboards until 31 December 2026. Both signs are bound now. This was found in GPUI's source and tested without a real
  keyboard. Other layouts have other signs above, which are not known here.
- **GitHub,** as an extension: pull requests with checks, conversation and changes, issues, Actions with logs, comments, approvals, checking out, new pull requests and
  issues. Everything goes through `gh`, tried with version 2.45. Tests use a stand-in for it. Lists, a pull request, its changes, an issue and a run were also read from
  the real github.com, for a large public repository. Nothing was written to the real one: comments, approvals, new pull requests and issues, and running jobs again were only tried with the
  stand-in, and checking out and pushing with the real `git` in a folder here.
- **Word wrap:** by words, also in the cells of notebooks and what they print, with rows that start under the text of their line. In large files the size of the scroll bar is an
  estimate, since not all rows are counted.
- **Copy and paste:** in texts, fields and terminals, by keyboard, menu and, on Linux, the middle mouse button. Tests paste
  from here into a shell on a stand-in for an SSH host. With the clipboard of a real desktop,
  copying, pasting and the middle mouse button were tried by a script in a GNOME 46 session without a screen, not by the tests.
- **Window:** minimize, maximize and close buttons, moving and resizing where the desktop leaves them to
  the program. The buttons were seen in pictures; minimizing and maximizing were not tried by a test.
- **Saving:** atomic; keeps permissions, symbolic links, byte order marks and line endings. Asks before
  overwriting a file that another program changed. Files are written in the background, and closing waits for that. Tests press keys
  while a file is being written, but not with a slow or full disk.
- **Colors for 79 languages,** recognized by file name or a script's first line, or chosen by
  clicking the language in the status bar. Work happens beside typing, and only up to what is on screen.
  Files over 20 MB or 300,000 lines stay plain, like in VS Code, and so do lines over 5,000 characters.
- **Several files at once:** tabs and files from the tree snap to the sides of the text when they are dragged there. A file can
  be on screen only once, and the division is not remembered for the next start.
- **Folders:** a file tree for a folder here or on an SSH host. It is read again when the window gets the
  focus (local folders), when a folder in it is opened, and with its refresh button.
- **Files in the tree** can be created, renamed, moved, copied and deleted, here, on hosts, and copied between them. Open tabs
  follow. Hosts were only tried with a stand-in for `ssh`, and the trash by its command alone.
- **Themes:** the 19 color themes of VS Code and three of this editor's own, with a preview while choosing. Code is
  colored by 20 kinds of text, so details can differ from VS Code, which has finer rules.
- **Closing with unsaved changes:** one question lists all files concerned. Save All, Don't Save and
  Cancel work by keyboard too, and clicking a file goes to it.
- **Terminal:** several shells, colors, scrollback, selection, links with Ctrl+click.
- **AI, local and hosted:** a chat panel and edits in the text with Keep and Undo. Tried with a real model
  in LM Studio. Claude and OpenAI-compatible services were only tried against imitations of their servers.
- **SSH:** files, folders, file lists and terminals on another computer, with the system's `ssh`. Whatever a
  login asks for (password, one-time code, captcha text, new host) appears in the terminal. Tried with a
  real OpenSSH server using keys, a new host, a slow jump host and an interrupted network; the other questions only with an imitation of `ssh`.
  The login stays when its terminal is closed, also behind a jump host, which was tried with a real server on the same computer.
- **Addresses on a host** are completed while they are typed, with the folders and files that are there, to open, save or
  download. Only tried with the stand-in for `ssh`, not yet with a real or slow host.
- **Downloads from a host:** files and whole folders, with progress and a button to stop. Tests compare 12 MB byte by byte, and cover
  taken names, links, stopping and archives with harmful names. Only tried with the stand-in for `ssh` on this computer.
- **One login for a host:** a real OpenSSH server counted one login for four terminals and choosing the host again, with a
  key that asks for a passphrase. A server that allows only two sessions for each login still asks for a new terminal.
- **Speed of SSH:** one shell stays on the host and answers for files and folders, so opening a small file takes one round
  trip. With 50 ms for a round trip and a shell that needs 0.3 s to start, that is 0.07 s instead of 0.44 s. Saving still
  starts a command each time, in the background.
- **Saved SSH hosts:** one JSON file, which also gets those in `~/.ssh/config`, with name, address, user, port, key, jump host, folder and, if wanted, a
  password. Passwords were tried with the real `ssh` against a test server, with both kinds of password login,
  a wrong password, and a jump host, which did not get the password.
- **Settings:** a dialog for fonts, themes, how texts look, typing, saving and extensions, kept in `settings.json`. A test writes and reads
  each of them.
- **Typing:** brackets and quotes in pairs, deeper lines after brackets, and the indentation that a file has already. Tested with several
  cursors, undo and other line breaks, but not with keyboards that compose quotes from two keys.
- **What is shown besides the text:** indent guides, whitespace, a ruler, matching brackets, the same text elsewhere, and three cursors.
  Seen in pictures.
- **Finding one's way:** the path above the text, headers of blocks, a minimap, color marks, Zen Mode, and a status bar that can be clicked.
  Blocks are found by indentation alone, not by grammar. Tests click in the first three, and pictures were looked at.
- **What was open last time** comes back: local files, their folder and the cursors. A test covers files that are gone, a second window
  and the setting that turns it off. Unsaved text is not part of it.
- **Work that the window does not wait for** (29 December 2026, release build, without a display). Texts over 1 MB are opened, searched,
  cleaned up, reverted and replaced in on a copy in the background, and so are commands on more than 1 MB of selected text, large pastes,
  and undoing any of this. The window's own part, for 100 MB with 1.7 million lines:

  | | Before | Now | All done after |
  |---|---|---|---|
  | Opening | about 150 ms | under 0.1 ms | 0.14 to 0.4 s |
  | Ctrl+S | 1.3 to 2 s | 1 ms | 0.6 to 3.5 s |
  | Replace All, 1.7 million places | not measured | 1 ms | 0.7 s |
  | Undoing that | 400 ms | 5 ms | 0.6 to 1.4 s |
  | Comment all lines | 1.3 s | 3 ms | 1.6 s |
  | Indent all lines | 950 ms | 3 ms | 1.2 s |
  | Copy 100 MB | 57 to 100 ms | 1 ms | 60 ms |
  | Paste 100 MB that was copied here | 650 ms | 15 ms | 0.7 to 1.8 s |
  | Paste 100 MB from another program | at least 260 ms | 12 ms | not measured |

  The two lines on pasting are from the real program with Wayland, in the GNOME session without a screen. There the text was compared
  after saving it, also with keys typed right after pasting, and so was what a terminal got. For this, GPUI's part for Linux was changed, see [CHANGES.md](vendor/gpui_platform_linux/CHANGES.md).
  With 6 MB, none of these takes more than 5 ms of it. After a quarter of a second the status bar
  says "Working…", which was seen in a picture. Keys that are pressed meanwhile come
  after it, without holding up the window. The window waits only if the cursor was moved
  with the mouse in between, or if what is being copied is pasted before it is there. Replace All starts again instead. Saving and closing wait
  too. Tests press keys in between. Before this, "Undo" of a large Replace All also left a cursor at each place; above 10,000 there is one now.
  `cargo test --release -p app --test window single_actions -- --ignored --nocapture` measures this for `LINES` lines, and
  `hard_situations` measures frames: typing in a wrapped line of 120 KB takes 1.3 ms (before 8.6 ms), with 2000 cursors 2.5 ms (before 4.9 ms).
- **Speed of drawing** with a release build, 50,000 lines and all of this: 1.4 ms a frame while typing (99%: 1.7 ms), and
  0.6 ms with the new parts turned off. Colors follow 2.8 ms after the key. Measured without a display on 29 December 2026.
- **Saving by itself** after a pause or when leaving the window, and cleaning up when saving. Leaving the window was not tried by a test.
- **Find in files:** on all cores, file by file in the order of the tree. This project takes about 0.02 s, and 1.6 GB of sources
  5 s. Not on SSH hosts.
- **Extensions:** the editor's own. They are added and removed in a list, run as separate native programs only
  while a file needs them, and can crash without harm. VS Code extensions are not supported any more.
- **PDF Reader,** the first extension: drawing, zoom, search, selection, copying, passwords, files on SSH hosts.
  244 pages of 10 files were compared with Poppler's drawing by a program: brightness differed by less than 1%
  on average on every page. A page takes 10 to 30 ms. The first page of a 198-page file shows after about 0.3 s, and
  reading all of its text for a search takes about 2 s, once.
- **Image Viewer,** the second extension: 15 kinds of images, moving ones, transparency, turned photos, and a preview
  for SVG texts. Tested with files that other programs made. A photo with 12 million pixels takes about 0.1 s
  (HEIC 0.2 s, JPEG XL 0.6 s) and 50 to 60 MB while it is open.
- **Video Player,** the third extension: H.264, H.265, VP8, VP9 and AV1 with sound, jumps to exact pictures, and videos
  that phones recorded upright. No FFmpeg: all decoders are written in Rust. In a sample file of each kind, every
  checked picture was the same as FFmpeg's to the last bit. On an 8-core laptop, 1080p plays with 30 pictures a second,
  one to one and a half cores (AV1 two and a half) and 60 to 150 MB. A jump takes 0.5 to 1.6 s at worst.
- **Structure Viewer:** atoms, bonds and cells, with colors by element, several steps, and files on SSH hosts.
- **VASP Input:** INCAR and KPOINTS from a POSCAR, or from a CIF or XYZ file that a POSCAR is made from. Tasks are cards with pictures, the settings
  that matter most come next, the rest is folded, and all can be searched. Accuracy, time and memory are always in view, and
  problems are listed at the top with a button that solves them. Seen in pictures, narrow and wide, dark and light. Values that it does not know stay as they
  are. The rules are common advice, such as the cutoff in POTCAR; no calculation was run to check them. Nor was any with the newer settings:
  optics, vibrations, elastic constants, mBJ, spin-orbit coupling, charges, thermostats, dipole correction and gentle mixing.
  Tests only check what is written to the files.
- **Quantum ESPRESSO Input:** the same for `pw.x`, with pseudopotentials found and read. The real `pw.x` 7.1 was given 300 inputs, for
  five materials, all six tasks and ten sets of options, also with antiferromagnets, spin-orbit coupling, charges and dipoles, without refusing one that the form had no warning for. Second steps
  (densities of states and bands) were run after an energy for silicon only. No results were compared with others.
- **Mesh Viewer:** VTK files as text and binary, packed with zlib or LZ4, with all usual cell shapes. For 27 files made with
  VTK 9.7, the points, cells, surface, slices and ranges are what VTK itself finds, and contours differ by at most 3%.
  With 2 million points, a grid shows after about 0.2 s and a list of cells after 2 s, and turning needs 10 to 60 ms a picture.
- **Jupyter Notebook:** text with formulas, code, pictures, tables as text, running, stopping, and saving that only changes the
  lines that it must. Tried with Python 3.12 and 3.13, with and without IPython, and with an imitation of `ssh`.
- **AtomForge:** the whole program, built from its source at a fixed commit, drawn off-screen and shown in a tab. All 41 of its
  own scripts that press its buttons pass this way; the one for its tutorial needs a CHGCAR that its source lacks, and got one of
  its test files. In the editor's window, tests with the real program cover the mouse, keys, typing, copying, undo, saving, the
  question before closing, projects, charge densities, trajectories, its theme, its manual, quitting, and files on a host, also
  from its own dialogs, with an imitation of `ssh` and with a real OpenSSH server on the same computer. On an 8-core laptop, a
  window of 1800 by 1100 pixels takes about 50 ms a picture while a small structure turns, and 140 MB. It uses no processor time
  while nothing changes.

## Other systems

GitHub's CI builds the editor on macOS and runs the tests of the text core, AI, SSH, dialogs, extensions
and shortcuts there. The other window tests run only on Linux, and nobody has used the editor on macOS.
There, folders on hosts lost broken links from their list. The command was changed on 29 December 2026, and has only been tried on Linux since.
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
- VS Code does much more: language servers, a marketplace. Part of the
  difference is work that this editor does not do yet, and it will get slower as that is added.
- VS Code runs its extension host even without extensions.
- The typing row compares different measurements: here key, text, layout and drawing commands in a test
  without a display; there everything the main thread did within 60 ms of a key, in a real window. The
  time until the screen shows a letter was not measured for this editor. VS Code finished its frame a
  median of 9.8 ms after the key, which includes waiting for the screen.

## Where the plan stands

| Phase of [PLAN.md](PLAN.md) | State |
|---|---|
| 0. Risky parts | Done on Linux. The host for VS Code's extensions passed and was then removed: it needed Node and doubled the memory |
| 1. A solid text editor | Mostly done. Missing: packages |
| 2. Files of science, near and far | Done in a first version: nine extensions, and SSH |
| 3. A developer's editor | Started: Git shows what has changed. Missing: commits, language servers, tasks |
| 4. AI core | Chat, and edits with Keep and Undo. Overlays and undo by step are in the core. No agents yet |
| 5. Public beta | Not started |

## The code

- Nine crates, a test kit and nine extensions. No file has more than 700 lines, apart from the generated themes, and each says
  what it is for. A test checks that, and that the documents name only files that exist.
- 448 tests ran on Linux with `tools/check.sh`, 157 of them in the real window without a display. Another 29 need a
  server, a model, files or AtomForge, and are run by hand.
- On 23 December 2026 the large files were split by topic, and the two test kits became one. What the editor does was not
  meant to change, and all tests from before still pass.

## Known gaps

- On macOS, pasting still waits until GPUI has copied the clipboard, which took about 40 ms for 100 MB on Linux before that was changed, and
  longer if another program is slow to hand it over. The same goes for builds with the feature `x11`, which is off by default.
- Files of more than 4 GB are not opened.
- Folded blocks are open again at the next start, and moving or copying a folded first line takes only that line. Headings of Markdown, regions and
  imports are no blocks. Without line numbers there are no arrows. The cells of notebooks have none.
- Neither the split view nor files on hosts come back at the next start. After a crash, a text from a host has lost its place there.
- Own shortcuts are typed as text, not by pressing the keys. The keys of notebooks, lists and dialogs, and those that move the cursor, cannot be changed.
- Fonts that have signs in colors cannot be used, since GPUI fails with their letters. The editor leaves them out.
- Git: only looking and undoing changes in a text. Staging, commits, branches and blame are for the terminal. Marks compare with the last commit, so staging changes
  nothing. Not on SSH hosts, and not for texts over 10 MB. Files that are kept elsewhere with Git LFS have no marks. The tab with changes has one
  column, and does not follow while typing. The tree does not notice what other programs change until the window is used again, or F5 is pressed in it.
- Find in Files cannot replace, does not work on SSH hosts, and does not notice changes until it is started again.
- Matching brackets are found by letters alone, also in comments and strings, and at most 50,000 letters away.
- Grammars and themes are built in; extensions cannot bring more. Icons are by kind of file, and there are no icon themes.
- GitHub: no merging, remarks on single lines, labels, closing, or lists of more than 50, and only github.com. Texts there cannot be selected or found, and pictures are links. A comment that is
  being written does not survive a crash. A branch that is pushed with an SSH key from an agent has to be pushed in the terminal first, since extensions do not
  get at the agent.
- Extensions can only show files as pages, pictures, videos, things in space, forms, notebooks or whole programs, and pages with lists and buttons for a repository. They cannot add commands, languages or problems yet, and nothing checks
  or confines them. Checking JSON for mistakes went away with VS Code's extension host, so Next Problem
  and Fix Problem have nothing to work on until the editor speaks to language servers itself.
- Images: only the first page of a TIFF file and the first picture of moving AVIF and JPEG XL files. Color profiles
  count for HEIC, AVIF and JPEG XL only, so some JPEG and PNG photos look a little pale. Above 16 million pixels,
  the real size is not perfectly sharp. No camera RAW, PSD, EXR or HDR files.
- HEIC uses the HEVC standard, which has patents. Anyone who distributes the Image Viewer should check that. The same
  goes for H.264, H.265 and AAC in the Video Player.
- Videos: a fault inside the AV1 decoder ends the Video Player, but not the editor. None was seen in 3,000 rounds of opening and
  jumping in one short file, whole and damaged. Before, a check that only debug builds have ended it now and then.
- Videos: decoding uses only the processor, not the graphics card, so 4K is likely to skip pictures. No AVI, WMV, MPEG-2,
  subtitles, choice of sound tracks, speed, or HDR colors. AC-3 and similar sound stays silent. On macOS and Windows
  nobody has tried the sound.
- Quantum ESPRESSO: only `pw.x`, written for version 7.1. Antiferromagnets can only alternate in the order of the atoms; others are
  written by hand. No U together with spin-orbit coupling. Vibrations and optics need other programs, which have no form. On hosts, pseudopotentials are only checked if they are beside the input.
- AtomForge: tried on Linux only. Building it needs a network, Python and `libsymspg-dev`; without them the editor is built, and the
  extension says that AtomForge is missing. On hosts, a dialog waits while a folder or a file is copied, and no slow or distant host was tried.
  After closing with unsaved changes it can go on for about a minute to keep them for recovery.
- Notebooks: only Python runs. No completion, widgets, `input()`, or drawings that need a browser. Formulas are written
  with letters, so large ones are hard to read. Find works after "Show as Text". Stopping has not been tried on Windows.
- VTK: no volume drawing, streamlines, AMR or HDF files. Curved cells are drawn straight between their corners.
- PDF: links, forms, notes and outlines do nothing. Scanned pages have no text to find.
- SSH: downloads cannot go on after an interruption. Closing the window during one ends it without a question, and can leave a hidden
  file or folder called `.tintwell-….part` behind. Downloaded files have the time of the download, not of the original.
- SSH: a server that allows only one session for each login (`MaxSessions 1`) cannot be used for files if it asks questions.
- SSH: captchas made of pictures need a link to a browser. Hosts whose
  shell offers only a menu can be used in the terminal, but not for files.
- AI: models cannot use tools or change several places at once, and chats are lost on exit.
- A change typed with several cursors takes several undos.
