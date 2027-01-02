# Recipes

Each says which files to change, in order. The compiler finds most of what is forgotten, and tests the rest.

## A command

Look at `ToggleHiddenFiles` as an example.

1. `crates/app/src/commands.rs`: add its name to `actions!`, and a line to the menu where it belongs:
   `"Hidden Files", "secondary-k h" => ToggleHiddenFiles;`. `secondary` is Ctrl, and Cmd on macOS. Every command has a
   shortcut that nothing else uses. Those that start with `secondary-k` go into an `OUTSIDE_TERMINAL` group, because
   programs in the terminal need Ctrl+K.
2. `crates/app/src/workspace/actions.rs`: connect it to a function in `actions`. If it cannot always be used, say when in
   `is_enabled`. If it is a switch, say whether it is on in `is_checked`.
3. Write the function in the file of `crates/app/src/workspace/` for its topic.
4. Do not change its name later without need, since `keys.json` of users has it.
5. Test it with its shortcut in `crates/app/tests/window/`.

`every_menu_entry_works_and_so_does_its_shortcut` checks that no shortcuts collide and that each one arrives. Commands on
the text itself, such as "Upper Case", are functions of `Editor` in `crates/editor/src/lines.rs`.

## An entry of a right-click menu

`crates/app/src/context_menus.rs` has what each thing in the window offers. Commands of the menu bar are named there as they are
called in it. Those that only the tree has are actions in `crates/app/src/tree.rs`, with their shortcuts in the same table, and
`crates/app/src/workspace/tree_files.rs` does the work. `Test::choose` opens such a menu and picks an entry.

## A setting

Look at `hidden_files` as an example, or at `looks.whitespace` for something that is drawn in texts.

1. `crates/app/src/settings.rs`: a field in `Settings`, its default, its name in the file (that of VS Code if it has the same
   setting), and reading and writing it.
2. `crates/app/src/workspace/options.rs`: what happens when it changes, in `apply_settings`.
3. `crates/app/src/preferences/rows.rs`: an entry in `LOOKS` or `HELP` if it is on or off, or else a `Number` or a `Choice`.
4. Add it to `every_setting_is_read_as_it_was_written` in `settings.rs`, test it in `crates/app/tests/window/helping.rs`, and mention it in README.md under Settings.

## A kind of file

- **For an extension that exists:** add the ending to `opens`, `previews` or `edits` in its `extension.json`, then the reader:
  - structures: `by_ending`, `by_content` or `by_name` in `extensions/structure-viewer/src/read.rs`, and a reader in
    `extensions/structure-viewer/src/programs/`. Add a short example to `extensions/structure-viewer/src/samples.rs`.
  - images: `extensions/image-viewer/src/decode.rs`, and a file in `extensions/image-viewer/tests/fixtures`.
  - simulations: `extensions/mesh-viewer/src/files.rs` decides who reads it. Everything becomes a `Mesh`.
- **Something new:** write an extension, see [extensions.md](extensions.md).
- **Colors for a language:** the grammars come from the crate `two-face`. Names of files that it does not know, and
  comments, are in `crates/app/src/file.rs`.

## A setting of VASP or Quantum ESPRESSO

Look at `NELM` or `electron_maxstep` as an example. Both extensions, `extensions/vasp-input/src/` and
`extensions/espresso-input/src/`, have the same files. What they share, such as pictures, is in `crates/calculation`.

1. `settings.rs`, or the file for its topic in `settings/`: where it goes in the file and the words behind it. If it is part of a suggestion, set it there too.
2. `fields/groups.rs`: a control with its usual range, in the function for its group: `make.number`, `make.choice` and so on.
3. `fields/changes.rs`: what a new value does to the files, and which values are refused.
4. `fields/explanations.rs`: a title, one or two paragraphs in plain words, and a picture. Pictures are in
   `crates/calculation/src/draw/`.
5. `fields/problems.rs`: a warning if some values do not fit the structure, and in `fix` the value that solves it.
6. A test in `tests.rs`, where `Desk` stands in for the editor.

Take facts from the manual of the program, and name what is only common advice as such. For Quantum ESPRESSO, ask the real program too:
`PW=/path/to/pw.x PSEUDO=/path/to/pseudo cargo test -p espresso-input -- --ignored`.

## Something on SSH hosts

1. Write the script for a POSIX shell, not for Bash, with arguments as `$1` and never pasted into it.
2. In `crates/app/src/ssh/files.rs`, use `Connection::ask` if it only reads and is quick, since it may run twice. Everything
   else uses `Connection::run`.
3. Call it with `cx.background_spawn` from `crates/app/src/workspace/remote.rs`.
4. Test it in `crates/app/src/ssh/tests.rs`, where a stand-in runs the scripts on this computer.

## A theme or a grammar

Themes are made from VS Code's, see "Updating the themes" in README.md. Do not edit `crates/app/src/themes.rs`.
