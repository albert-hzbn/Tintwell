<p align="center">
  <img src="crates/app/icons/tintwell.svg" width="128" alt="The logo of Tintwell, a drop of ink">
</p>

<h1 align="center">Tintwell</h1>

A native editor in Rust with its own extensions, which cost nothing while they are not used. See [PLAN.md](PLAN.md) for the goals and
[STATUS.md](STATUS.md) for what works today.

## Build and run

Needs [rustup](https://rustup.rs), which installs the right Rust by itself.
On Linux also the development packages for `xkbcommon`, `wayland`, `xcb`, `fontconfig` and `freetype`.

```sh
tools/extensions/build.sh              # builds the editor and the extensions that come with it
target/release/tintwell FILE         # or a folder
```

`cargo run -p app` works too, but new extensions may need the editor that is built with them. To ship it, run
`tools/extensions/build.sh dist` and keep the `extensions` folder beside the program.

On Linux, `tools/linux/install.sh` adds the program with its icon to the desktop's list, for you only. It takes the same
profile as the build.

## Menus and shortcuts

Every command is in the menu bar with its shortcut, and in the command palette (Ctrl+Shift+P, or
Cmd+Shift+P on macOS). `F10` or `Alt` with a menu's first letter opens the menus from the keyboard;
Selection is `Alt+S` and Git is `Alt+I`. Help > Keyboard Shortcuts searches all of them.

**Your own shortcuts:** Help > Change Shortcut (`Ctrl+K Shift+S`), or "Keyboard shortcuts" in the settings, asks for a command and then for
its new keys, which you type as text, such as `Ctrl+Alt+S`. "As usual" goes back. Help > Shortcuts as a File (`Ctrl+K Shift+F`) opens
`keys.json`, which counts as soon as you save it:

```json
{ "File: Save All": "Ctrl+Alt+S", "Fold": ["F7", "Ctrl+K Y"], "Minimap": "" }
```

Commands have the names of the menus, with or without the menu, and those of the file tree start with `File Tree:`. Several shortcuts
go in a list, and an empty one takes the shortcut away. Another command that had the same keys has none afterwards. What cannot work,
such as `Ctrl+K` alone, is said and left out. Other open windows use the new shortcuts when they are started again. Keys that are no
commands, such as the arrow keys, stay as they are.

## Several files at once

Drag a tab, or a file from the tree, to the left, right, top or bottom of the text. A highlight shows where it will go. In the
middle it takes the place of what is there. The lines between the files can be dragged, and tabs can be dragged into another
order. View > Split Right (`Ctrl+\`), Split Down (`Ctrl+K Ctrl+\`), Next Split (`F6`) and Close Split (`Ctrl+K X`) do it by
keyboard. A file can be on screen only once.

## Finding your way in a text

- **The path above the text** shows the folders of the file and the blocks that the cursor is in, such as a function in a class.
  Click a folder to see it in the tree, or a block to go to its first line. Files on hosts and new texts show less of it.
- **Block headers:** while you scroll, the first lines of the blocks around the text stay at the top. Click one to go there.
- **Folding:** the arrows between the line numbers and the text, which appear under the mouse, hide a block below its first line and show
  it again. So do Fold (`Ctrl+Shift+[`) and Unfold (`Ctrl+Shift+]`) at the cursor; Fold again takes the block around it. `Ctrl+K Ctrl+0` folds
  all and `Ctrl+K Ctrl+J` unfolds all. What is hidden stays in the text, and searching, going to a line and undoing open the block they lead into.
  Blocks are known by how far their lines are indented.
- **The minimap** at the right edge is a small picture of a text that is longer than the window. Click or drag in it to move.
- **Color marks:** a color such as `#86a5ff` in a text has a bar of that color below it.
- **The status bar** can be clicked: the position goes to a line, the indentation, line breaks and language can be changed.
- **Zen Mode** (`Ctrl+K Z`) leaves only the text, in the middle of the window. The same keys bring the rest back.

The View menu and the settings turn each of these on and off.

## What was open last time

Started without a file or folder, the editor opens the files and the folder that were open last, with the cursor where it was.
Left out are files on SSH hosts, and what you chose not to save. While one window is open, others start
empty. "Open the last files" in the settings turns this off. The start page also lists recent files if there is room.

## After a crash

Texts that are not saved, also those that never were, are written down about a second after you type (texts over 10 MB every ten seconds). If the
editor or the computer stops, they are back at the next start, still unsaved, and undoing leads to what is in the file. If another
program changed the file meanwhile, saving asks first. A text from an SSH host comes back as a new text, to be saved there again. The
copies are in the folder `unsaved` of the editor's data folder, which only you can read, and go away when you save, close or quit.

## Folders

File > Open Folder (`Ctrl+K Ctrl+O`) shows a folder's files beside the text; open tabs stay. While connected
to an SSH host, it opens a folder there, see [SSH](#ssh). `Ctrl+Shift+E` goes to the tree and back, and the arrow keys and
Enter work in it. Go to File and new terminals use the opened folder too.

The eye above the tree, or View > Hidden Files (`Ctrl+K H`), shows or hides files and folders whose names start with a
dot. The choice is remembered. Go to File finds them in any case, and Git's own `.git` is never in the tree.

## Git

In a folder or file that belongs to a Git repository, the editor shows what differs from the last commit. It needs the program `git`.

- **Beside the lines:** a blue bar for changed lines, a green one for new lines, and a short red one where lines were deleted. The marks
  follow while you type, and the minimap has them too. `Alt+F5` goes to the next change and `Shift+Alt+F5` to the one before.
- **Undo Change at Cursor** (`Ctrl+K Ctrl+R`) brings back the lines of the last commit, at the cursor or in all that is selected.
- **Show Changes** (`Ctrl+K Shift+G`) opens a tab with the whole file, where deleted lines are red and new ones green. The same keys lead back
  to that line of the file. The tab is brought up to date when you save or come back to it.
- **In the file tree,** the letter behind a name says what happened: M changed, A added, U new and unknown to Git, R renamed, D deleted, ! in conflict. A
  dot marks folders with changes in them.
- **The status bar** shows the branch and how many files have changed. Click it, or press `Ctrl+Shift+G`, to list them. Enter shows the changes of one.

Commits, branches and everything else that changes the repository are for the terminal. The marks notice when you use Git there. Files on SSH
hosts have no marks. Filters and other programs that a repository itself sets up are never run, since it may come from anywhere.

## Extensions

View > Extensions (`Ctrl+Shift+X`) lists them. Enter adds one, or offers to remove one that was added. Opening a
file that one of them can show offers to add it. So far there are ten:

- **PDF Reader** shows PDF files. The arrow keys, Page Up and Page Down, Space, and Home and End move; Ctrl+G
  goes to a page. Zoom, Find and copying work as in texts. It handles files with a password and files on
  SSH hosts, and never writes to them. Links and forms do not react to clicks.
- **Image Viewer** shows PNG, JPEG, GIF, WebP, AVIF, HEIC, JPEG XL, BMP, ICO, CUR, TIFF, TGA, QOI, PNM and SVG.
  GIF, WebP and PNG files can move. Images fit the window; a double click switches to their real size and back,
  and the mouse drags them. SVG files open as text, and View > Open Preview (`Ctrl+Shift+V`) shows the drawing in
  another tab, which follows each save.
- **Video Player** plays MP4, M4V, MOV, MKV, WebM and 3GP files with H.264, H.265, VP8, VP9 or AV1 pictures and AAC,
  MP3, Opus, Vorbis or FLAC sound. Space plays and pauses, the left and right arrow keys go 5 seconds back and
  on, `M` turns the sound off and on, and the bar below goes to any place. It pauses while another tab is in front.
- **Structure Viewer** shows atoms, bonds and cells from the files of VASP, Quantum ESPRESSO and other programs, and
  XYZ, CIF, PDB and more. The mouse turns the structure, the wheel zooms, and Shift with the mouse moves it. Files such
  as POSCAR open as text, and "Open Preview" shows them. Files with several steps play like a video.
- **VASP Input** writes INCAR and KPOINTS. Open one of them and click "Edit with Pictures" at the lower right, or start
  with File > New from Extension (`Ctrl+K Ctrl+N`) in a folder with a POSCAR, or with a CIF or XYZ file to make one from.
  Pick a task from the cards and how exact it should be; everything else follows. The settings that matter most are open, and
  the others are under "More settings". The bars at the top show how accuracy, time and memory change with each choice. What does
  not fit the structure is listed below them, with a button that sets a better value; a click on "to check" hides that list.
  To find a setting, type its name or tag, such as `ENCUT`, after `/` or `Ctrl+F`. Each
  setting has a picture of what it does and a green range of usual values. The files are open beside it, can be changed
  by hand, and are saved with `Ctrl+S`. The suggestions are a start and not a check of results.
  One sentence at the top says what the files do, "Fix all" takes every better value at once, and "Hide explanations" makes
  room for the settings. Besides the usual tasks there are optical properties, vibrations and elastic constants. Spin-orbit
  coupling, a charge, U for each element, surfaces with two different sides, and help if the electrons do not converge are there too.
- **Quantum ESPRESSO Input** does the same for `pw.x`, in one file such as `pw.in`. It takes the structure from a CIF, POSCAR
  or XYZ file in the folder, finds pseudopotentials there, in `pseudo`, in `~/espresso/pseudo` or in those of the system, and
  sets the cutoffs that they ask for. An input that you have is known by its text, whatever its name is, and only the
  settings that you change are written. For an antiferromagnet, "Alternating" makes the two kinds
  of atoms that `pw.x` needs, and spin-orbit coupling takes the pseudopotentials for it if the folder has them. Densities of states and bands need a single energy first, with the same name.
- **Mesh Viewer** shows what simulations write for VTK (`.vtk`, `.vtu`, `.vtp`, `.vti`, `.vtr`, `.vts`, their parallel
  forms, `.pvd` and `.vtm`): surfaces, edges, slices, contours, arrows and particles, colored by any field, and moved by
  a displacement. Numbered files and `.pvd` lists become steps that play. From SSH hosts, only the steps you look at are copied.
- **Jupyter Notebook** shows, changes and runs `.ipynb` files. `Shift+Enter` runs a cell and goes on, `Ctrl+Enter` runs it, and
  `Escape` leaves it. Then `A` and `B` add a cell above or below, `D D` removes one, `M` and `Y` make it text or code,
  `I I` stops the work, `0 0` starts Python anew, and `Ctrl+Z` undoes. It needs Python, but not Jupyter: a `.venv` near
  the file or the usual `python3`, or the one you type after a click on its name. A notebook on an SSH host runs there.
  Nothing runs before you ask for it. "Show as Text" at the lower right shows the file itself.
- **AtomForge** is [the whole program](https://github.com/albert-hzbn/AtomForge) in a tab, to build, edit and analyse structures,
  with its own menus, shortcuts and dialogs. "Open in AtomForge" shows a CIF, POSCAR, XYZ or other structure in it, and CHGCAR and
  Cube files open in its workspace for charge densities, and XDATCAR files in its playback. `.afproject` files open in it
  directly, and File > New from Extension starts an empty project. A dot in the tab stands for unsaved changes, and `Ctrl+S` saves
  them. While it has the keyboard, it gets most shortcuts; `Ctrl+Shift+P` still opens the commands of the editor. With View >
  Theme > Match the system it is as light or dark as the editor. Its manual opens in a tab with the PDF Reader. For a file on an
  SSH host, its dialogs show the folders of that host too, under its name. What you open there is copied here, what you save goes
  back, and the dot stays until it is there.

All but AtomForge zoom with `Ctrl +`, `Ctrl -` and `Ctrl 0`, with Ctrl and the mouse wheel, and with the buttons at the lower
right. What is under the mouse stays there. For images and videos the wheel zooms without Ctrl too.

- **GitHub** is for folders whose repository is on GitHub, see below.

An extension is a folder with a program and an `extension.json`. "Add from a folder" takes any such folder:

```json
{
  "id": "pdf-reader", "name": "PDF Reader", "version": "1.0.0", "description": "Shows PDF files",
  "program": "pdf-reader", "protocol": 1, "opens": ["pdf"]
}
```

Endings in `"previews"` instead of `"opens"` are for files that stay texts and get a preview, and `"preview_names"` does the
same for names such as `poscar`, and `"preview_texts"` for first words of lines such as `&system`. If several fit, there is a button for each. Endings in `"edits"` are for texts that the extension shows in its own way while they are
changed, and `"creates"` lists files for New from Extension.

The program starts when a file needs it, serves all tabs with such files, and ends with the last of them. It
talks over its standard input and output, as described in `crates/extension/src/message.rs`, so it can be
written in any language; Rust programs can use `extension::serve`. Today extensions can show files as pages,
pictures, videos, things in space, forms, notebooks or whole programs, and pages with lists and buttons for a repository, nothing else. They run with all rights of the user and are not checked, so only add those you trust.

## GitHub

Git > Pull Requests and Issues (`Ctrl+K Shift+R`) shows what is on GitHub for the repository of your folder, and offers to add the
extension the first time. It needs GitHub's program [`gh`](https://cli.github.com), and once `gh auth login` in the terminal. The login stays
with `gh`; the editor and the extension never see it.

- **Pull requests:** the list, searched with the words that GitHub has, such as `is:closed author:@me`; one with its checks, conversation and
  changes; comments and approvals. **Check Out** switches your folder to its branch, and reads open files without unsaved changes again.
- **New Pull Request** takes the branch that you are on, with the title and description of your last commit, and pushes it if needed.
- **Issues:** the same list and search, reading, commenting and writing new ones.
- **Actions:** what has run, each step, and the log of what failed, which can run again. While something runs, the page follows it.

The arrow keys, Tab and Enter work everywhere, `Escape` goes back, and `Ctrl+Enter` sends a comment. Except for a comment that you send, everything that others
will see asks first. What you type stays while you look at other pages, and closing the tab asks before it is lost, but it does not come
back after a crash. Merging, remarks on single lines, labels and closing are for the browser, where "Open in Browser" leads. Only
github.com works, not GitHub Enterprise.

## Settings

File > Settings (`Ctrl+,`) changes these, and opens the files for SSH hosts and AI models. Changes count at once. They are kept in
`settings.json` in the editor's data folder, which can be edited too, under VS Code's names where it has the same setting.

- **Fonts and sizes, Interface font, Themes:** the font for code, its size, the height of lines, the font and size of everything around the
  text, and the color theme. Fonts with signs in colors, such as emoji fonts, are not offered, since they cannot be drawn as text.
- **Window:** the status bar, the path above the text, hidden files, the side of the file tree, and opening the last files.
- **Editor:** line numbers, also counted from the cursor, word wrap, the ground of the current line, indent guides, whitespace,
  matching brackets, other places with the selected text, the minimap, block headers, color marks, a blinking cursor, scrolling past the
  end, ligatures, how many lines stay in view around the cursor, a ruler, and the shape of the cursor.
- **Typing and saving:** see below.
- **Extensions:** adding and removing them.

## Typing and saving

Brackets and quotes get their second half, which can be typed over, and Backspace removes an empty pair. Typed over a selection,
they go around it; press Delete first to replace it. A new line after an opening bracket is indented once more. Both can be turned off.

A file that is indented with tabs, or with 2, 3, 4 or 8 spaces, keeps that way; "Detect indentation" turns this off. Others get
the tab size and "Indent with tabs" of the settings. The status bar shows what is used, and how lines end.
View > Change Indentation (`Ctrl+K Shift+T`), or a click on it in the status bar, chooses another one for a file.

File > Auto Save (`Ctrl+K F`) saves files on this computer one second after the last change. "Save by itself" in the settings can also
do it when you leave the window. It never overwrites what another program changed, and leaves out new texts, `settings.json`, `keys.json`
and files on hosts. When you save yourself, the editor can also remove spaces at the ends of lines, but not in Markdown, and end the file with a
line break. Both are off at first.

The Edit menu sorts lines, removes duplicates (the selected lines, or all), changes letters to Title Case, and switches between tabs and
spaces and between the line breaks of Linux and Windows.

## Find in files

Edit > Find in Files (`Ctrl+Shift+F`) looks through the folder that is open, with what is selected. The arrow keys and Enter, or a click,
go to a place. `Alt+C`, `Alt+W` and `Alt+R` are for letter case, whole words and regular expressions, and `Escape` closes the panel.
Changes that are not saved count too. Left out are files that Git ignores, that are not text or are larger than 10 MB, and hidden files
while the tree hides them. It ends after 10,000 places. It cannot replace yet, and does not work on SSH hosts.

## Word wrap

View > Word Wrap (`Alt+Z`), also in the right-click menu of a text, lets long lines go on in the next row, also in
the cells of notebooks. It is remembered.
The arrow keys, Home and End then go by rows; pressed again, Home and End go to the ends of the line. The text itself does not change.

## Themes

View > Color Theme (`Ctrl+K Ctrl+T`) offers three themes of its own (Tintwell Dark, Light and Dusk) and all color themes
that come with VS Code, and shows each one while you move through the list. The choice is kept in `settings.json` in the editor's data folder
(`~/.local/share/tintwell` on Linux), under VS Code's name for it, `workbench.colorTheme`.
[THEME_LICENSES.md](THEME_LICENSES.md) has their licenses.

## Languages

Text gets colors by its language, which comes from the file name or a script's first line. Clicking the
language in the status bar changes it. The grammars come from the
[`bat`](https://github.com/sharkdp/bat) project; [GRAMMAR_LICENSES.md](GRAMMAR_LICENSES.md) has their licenses.

## Terminal

Ctrl+` shows it. Keys that programs in it need, such as Alt+F, go to the program inside. The shortcuts for tabs, zoom,
AI and the terminal itself still work there.

`Ctrl+V` and `Ctrl+Shift+V` paste, also into a shell on an SSH host. `Ctrl+Shift+C` copies, and so does `Ctrl+C` while something
is selected; otherwise it stops the program as usual. On Linux the middle mouse button pastes what is selected. In Vim, use
`Ctrl+Q` where you would press `Ctrl+V` to select a block.

## Right click

Texts, tabs, the space beside the tabs, the file tree, the terminal and its tabs, fields, and what extensions show each
have a menu of their own.

- **Tabs:** close this one, the others, those to the right or left, the saved ones or all, copy the path, show the file in the
  tree, or split the view. Tabs with unsaved changes ask first.
- **File tree:** create, rename, cut, copy, paste and delete files and folders, open them to the side or in a terminal, and copy
  their paths. It works the same on SSH hosts. A file copied here can be pasted on a host and the other way round: copy
  it, connect or disconnect, and paste. Files copied in a file manager can be pasted if it also copies their paths as text. Pasting
  never replaces a file. On this computer, Delete offers the trash first; on a host there is only deleting for good.

## SSH

Remote > Connect to SSH Host offers the hosts in `~/.ssh/config` and takes others, such as `user@host`. It
uses the system's `ssh` with its keys, agent and jump hosts. If logging in needs an answer, `ssh` asks in
the terminal and the editor never sees it. From then on files, new texts and terminals belong to the host,
until Remote > Disconnect.

**Choosing a folder:** File > Open Folder and Remote > Browse Host (`Ctrl+Alt+B`) show an address, and below it the folders and
files that are there. Go on typing and the list follows. Enter or a click goes into a folder, `Tab` completes the name,
`../` goes up, and "Open this folder" shows it in the file tree. To go somewhere else, type or paste a whole address behind the
old one: `//` starts again at the root and `~/` in your home folder. Saving a new text on a host works the same way.

**Downloading:** right-click a file or folder in the tree and choose "Download…" (`Alt+Shift+D`), or choose one with Remote >
Download from Host (`Ctrl+Alt+G`), and then a folder on this computer. A message shows how much has arrived and has a button to stop.
Nothing is replaced: if the name is taken, the download gets another one. Links inside of a folder are left out, and the message says how
many. Folders need `tar` on the host.

All connections are in one file, `ssh.json` in the editor's data folder. Remote > Edit SSH Hosts (`Ctrl+Alt+H`) opens it, and
"Edit" or `Ctrl+E` in the list for connecting opens it at that host. Remote > Add SSH Host (`Ctrl+Alt+A`) adds an example to
fill in, and after connecting to a new host the editor offers to save it there.

Hosts in `~/.ssh/config`, where VS Code keeps them, are copied into the file, each of them once. From then on only the
copy counts here, and it can be changed or deleted; `~/.ssh/config` stays as it is, and later changes to a host there are
not copied. If a host uses options that the file does not have, its name stays the address, so that `ssh` still finds them.

Only `host` is required:

```json
{
  "hosts": [
    {
      "name": "Web server",
      "host": "example.com",
      "user": "me",
      "port": 22,
      "identityFile": "~/.ssh/id_ed25519",
      "proxyJump": "me@jump.example.com",
      "folder": "/srv/www",
      "password": ""
    }
  ]
}
```

`folder` opens after connecting. `password` logs in without asking, but **it is stored as plain text, so a key is
the better choice**: any program you run and any backup can read it. The editor keeps the file readable for you
alone, gives the password only to `ssh` and only for that host's own question, and does not send this file to AI
models. A saved password needs OpenSSH 8.4 or later. If it is wrong, `ssh` asks in the terminal as usual.

One login is enough for a host: new terminals, other folders and choosing the host again use it until you disconnect or
close the window, even if you close the terminal in which you logged in. If a new terminal asks again, the server allows few sessions for each login (`MaxSessions` in its
`sshd_config`), which only its administrator can change. An `ssh` that you type yourself is a login of its own.

A login may take ten minutes, also behind a jump host, and a connection survives
about three minutes without a network. The host needs nothing but a POSIX shell with the usual tools.

## AI

AI > Choose Model lists the models of every service that answers. Nothing is sent before you choose one,
and afterwards only when you ask. The panel says whether a model runs on this computer or where the text goes.

| Service | What it needs |
|---|---|
| Ollama, LM Studio, llama.cpp | Their server running on its usual port |
| Claude | `ant auth login   # or set ANTHROPIC_API_KEY, ant CLI: https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart` |
| OpenAI, OpenRouter | `OPENAI_API_KEY` or `OPENROUTER_API_KEY` |
| Anything else with an OpenAI-compatible address | An entry in AI > AI Settings, as below |

```json
{ "providers": [{ "name": "Work", "url": "https://models.example.com/v1", "key_variable": "WORK_KEY" }] }
```

Settings name the environment variable that holds a key, never the key. Services with a key need `https`,
unless they run on this computer. An edit by a model is marked and waits for Keep or Undo; its undo works
even after you typed elsewhere. Claude Opus 5.6 needs an organization with 30-day data retention. If a
Claude model's safety checks decline a request, the API may let another Claude model answer it.

## Changing it

[AGENTS.md](AGENTS.md) is the way in, for people and for language models. It has the rules, and leads to
[how it works](docs/architecture.md), [recipes](docs/recipes.md) for common changes, [writing extensions](docs/extensions.md),
[tests](docs/testing.md), and [a list of all files](docs/modules.md).

| Folder | Contents |
|---|---|
| `crates/app` | The window with menus, tabs, terminal, SSH and AI panel, built on GPUI |
| `crates/text`, `crates/editor` | Text with an edit log and undo by step; cursors and commands, independent of the screen |
| `crates/syntax` | Colors for programming languages |
| `crates/ai` | Language models, local and hosted |
| `crates/extension` | Adding, removing and running extensions, and what is needed to write one |
| `crates/space`, `crates/atomforge` | For extensions: draws things in space; reads atomic structures, translated from AtomForge |
| `crates/markdown` | For extensions: how texts in Markdown look |
| `crates/calculation` | For extensions: what the forms for VASP and Quantum ESPRESSO have in common |
| `crates/testing` | Drives the real window in tests |
| `extensions` | The ten extensions, each a program of its own |
| `tools` | Checking, building and installing, starting an extension, themes, and the comparison with VS Code |

```sh
tools/check.sh                    # format, lints and all tests
tools/extensions/new.sh table-viewer "Table Viewer" "Shows tables" csv    # starts an extension that works
cargo run --release -p text --example bench

# Against the installed VS Code, with a temporary profile. Opens and closes windows for about ten minutes.
cargo build --profile dist -p app && node tools/bench/compare.mjs
```

## Updating the themes

Put a new commit of VS Code in `tools/themes/VSCODE_COMMIT`, run `tools/themes/fetch.sh` and
`node tools/themes/generate.mjs`, and run the tests. Nothing else needs Node or VS Code's source.
