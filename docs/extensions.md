# Extensions

An extension is a program with an `extension.json`. It runs only while a file needs it, and talks to the editor over
standard input and output. It says what to show, and the editor shows it: so all of them zoom, scroll and find in the
same way.

## Start one

```sh
tools/extensions/new.sh table-viewer "Table Viewer" "Shows tables" csv
tools/check.sh table-viewer
tools/extensions/build.sh dev && target/debug/tintwell    # then View > Extensions
```

This makes a folder in `extensions/` that works and has a test. Change its `src/main.rs`.

| File | What it is |
|---|---|
| `extension.json` | What it is called, and which files it is for |
| `src/main.rs` | Answers the editor. Reading and drawing go into files of their own |
| `tests/window.rs` | Drives the real editor with the real extension, see [testing.md](testing.md) |
| `tests/fixtures/` | Small files that other programs made |
| `LICENSES.md` | Made by `tools/extensions/licenses.py ID` when dependencies change |

## `extension.json`

| Name | Meaning |
|---|---|
| `id`, `program` | The name of the folder: lowercase letters, digits and dashes |
| `name`, `description` | What people read |
| `version` | The same as in `Cargo.toml`. If it differs from the one that was added, the editor offers an update |
| `protocol` | 1 |
| `opens` | Endings of files that it shows, such as `pdf` |
| `previews` | Endings of texts that stay texts and get "Open Preview", such as `svg` |
| `preview_names` | The same for names, such as `poscar` |
| `preview_texts` | The same for first words of lines, such as `&system`, in lowercase. It comes before the others |
| `preview_label` | Another text for that button |
| `edits` | Endings of texts that it shows in its own way while they are changed, such as `ipynb` |
| `repositories` | Hosts such as `github.com`. It is then for the folder of a repository that is published there, with Git > Pull Requests and Issues |
| `creates` | Files for File > New from Extension, each with `name` and `file` |

`crates/extension/src/manifest.rs` reads it.

## The program

`main` calls `serve(view)`. `view` runs once for each file, on a thread of its own. It reads `session.path` and calls
one of these, with a function that answers the questions that follow:

| Call | Shows | Is asked for | Example |
|---|---|---|---|
| `show` | Pages | `Draw`, `Text` | `extensions/pdf-reader/src/main.rs` |
| `show_picture` | One picture, or frames that move | `Draw` | `extensions/image-viewer/src/main.rs` |
| `show_video` | A video | `Watch`, `Play`, `Seek`, `Volume` | `extensions/video-player/src/main.rs` |
| `show_solid` | A thing in space that can be turned | `Look` | `extensions/structure-viewer/src/main.rs` |
| `show_form` | Fields that write text files | `Fill` | `extensions/espresso-input/src/main.rs` |
| `show_notebook` | Cells that are changed and run | `Work` | `extensions/notebook/src/main.rs` |
| `show_board` | Pages with lists, texts, fields and buttons | `Press` | `extensions/github/src/main.rs` |
| `show_program` | A program with its own interface | `Drive` | `extensions/atomforge-app/src/main.rs` |

Or it says why not: `refuse(reason)`, `needs_password()`, or `needs(name)` for a file beside this one, which the editor then
copies from the host. `session.beside` has the names there.

`crates/extension/src/message.rs` describes all questions and answers, `crates/extension/src/form.rs` forms and their drawings, and
`crates/extension/src/notebook.rs` notebooks.

## Forms

The texts are the only state: each `Fill` has them, and the answer has the fields and the texts that changed. Put what everybody
needs into the first groups, and fold the others with `is_folded` and a `summary` of their values. They then come under "More settings".
Use `Control::Cards` only for the choice that decides about the rest. In a `Choice`, what is in brackets at the end of a name explains it.
Say with `ends` what the ends of a slider mean. `title`, `about`, `summary` (what happens, in one sentence) and `meters` are always on screen. A field with a `problem` is listed
above all groups, and `suggested` gives it a button that solves it. `crates/calculation/src/controls.rs` helps with this.

## Pages with lists and buttons

These are for what is not in a file. `session.path` is the folder of the repository. Each `Press` says which row or button was pressed, with what is in the
fields, and the first one is empty. The `Board` that answers it is the whole page. `crates/extension/src/board.rs` describes both.

- Answer with the same page and a `note` if something goes wrong. After `Answer::failed` the user has to start over.
- What is typed stays in the editor. Fields with `is_draft` are asked about before they are lost, and `clear` empties those that were used.
- A button that others will notice, or that is hard to undo, has a `question`.

## Whole programs

A `Drive` has the size of the tab and what the mouse and the keyboard did. The `Driven` that answers it has the new picture, or none if
nothing changed, and says how long to wait before asking again, whether there are unsaved changes, and whether the program has ended.
`crates/extension/src/program.rs` describes both.

For a file on a host, `session.top` is a folder that stands for the whole host. A `Driven` with `needs` gets a folder or a file below it, and the
next `Drive` says with `got` whether it is there. Files that were only listed are empty. What the program writes there goes to the host.

AtomForge is made with egui. `extensions/atomforge-app/eframe` takes the place of the library that gives such programs a window: it draws
off-screen, and talks over a socket in a private folder. `tools/extensions/atomforge.sh` gets the source of AtomForge at a fixed commit, applies
`extensions/atomforge-app/atomforge.patch`, and builds it. For a newer AtomForge, change the commit there, run the tests in [testing.md](testing.md), and
write the licenses again with `tools/extensions/licenses.py atomforge-app FOLDER af-app`, where `FOLDER` is `rust` in that source.

## Rules

- Pixels are blue, green, red and opacity, one byte each, row by row. The colors are not multiplied by the opacity.
- Only answers go to standard output. `println!` would break the connection.
- Files may be damaged or huge. Refuse them with a reason that helps. A panic loses only that file, but says nothing useful.
- Answer quickly. While something moves, `Look` has `rough`, which asks for speed instead of beauty.
- Use all cores for drawing, but keep little in memory.
- Things in space: make a `Scene` and let `space::draw` do the rest.

## Changing the protocol

Editor and extensions of one build fit together, but people may have added older ones. So new fields get
`#[serde(default)]`, and old ones stay. `PROTOCOL` in `crates/extension/src/manifest.rs` goes up only if old extensions
cannot work any more. For a new kind of thing to show, change `Ask` and `Answer` in `crates/extension/src/message.rs`, add
a `show_…` in `crates/extension/src/serve.rs`, and draw it in a file of `crates/app/src/viewer/`.
