# Modules

Every source file, with the first sentence of its comment. Made by `UPDATE=1 cargo test -p testing --test structure`; do not edit.

## crates/ai

- `src/claude.rs`: Claude, through the Anthropic API.
- `src/compatible.rs`: Services that speak the protocol of OpenAI, on this computer or hosted.
- `src/lib.rs`: Language models, on this computer or hosted, behind one small interface.
- `tests/providers.rs`: Talks to small servers on this computer that answer as the real ones do.

## crates/app

- `src/blocks.rs`: Draws texts with headings, lists, tables and pictures, which extensions send as blocks.
- `src/board/drawing.rs`: How a page of an extension looks.
- `src/board.rs`: Shows a page of an extension with lists, texts, fields and buttons, and says what was pressed on it.
- `src/clipboard.rs`: Copying and pasting, also with what is selected on Linux, which the middle mouse button pastes.
- `src/commands.rs`: Every command that has a menu entry, with its shortcut.
- `src/context_menus.rs`: What a right click offers, for each thing in the window that has such a menu.
- `src/editor_view/behind.rs`: Commands that take a moment in large texts.
- `src/editor_view/blinking.rs`: Lets the cursor blink, if that is wanted, while the text has the keyboard.
- `src/editor_view/blocks.rs`: Which blocks a line is in, known from how far lines are indented, and their first lines at the top of the view.
- `src/editor_view/changes.rs`: What differs from the last commit: marks beside the lines, going between them, and texts that show both.
- `src/editor_view/color_marks.rs`: Shows colors that are written in the text, such as `#86a5ff`, below their letters.
- `src/editor_view/element.rs`: Drawing the text, its lines, colors and cursors.
- `src/editor_view/folds.rs`: Folding: blocks whose lines are hidden below their first one.
- `src/editor_view/guides.rs`: What can be shown besides the text: whitespace, indentation, a ruler, brackets that belong together, and other places with the selected text.
- `src/editor_view/marks.rs`: Problems and matches that are marked in the text.
- `src/editor_view/minimap.rs`: A small picture of the text beside the scroll bar, for finding one's way in long files.
- `src/editor_view/mouse.rs`: Clicking, dragging and scrolling.
- `src/editor_view/typing.rs`: What the system's input methods need, also for composing characters.
- `src/editor_view/wrapping.rs`: Rows of long lines, which go on below when words are wrapped.
- `src/editor_view.rs`: Draws an `Editor` and turns input into commands.
- `src/file.rs`: Reading and saving files without losing anything.
- `src/form/controls.rs`: How the fields of a form look: cards, choices, sliders, switches and words.
- `src/form/drawing.rs`: How pictures and explanations look.
- `src/form/folding.rs`: Which groups and fields are shown, and the list of what has to be checked above them.
- `src/form/head.rs`: What is above the fields of a form: what it is for, how good it gets, what is wrong, and the search.
- `src/form/numbers.rs`: Values and their places on sliders.
- `src/form.rs`: Shows the form of an extension: its fields, and what the chosen one does beside or below them.
- `src/git/lines.rs`: Which lines differ between two texts, and both texts in one.
- `src/git/tests.rs`: Repositories that are made for the test, read with the real `git`.
- `src/git.rs`: What Git knows about a folder: its branch, which files have changed, and how they were in the last commit.
- `src/hosts.rs`: SSH hosts that the user has saved, in a JSON file that is meant to be edited by hand.
- `src/icons.rs`: Small drawings in one color, and which one a file gets.
- `src/kernel.rs`: Runs the program behind a notebook, here or on a host, and passes on what it says.
- `src/lib.rs`: The window: everything that can be seen, and what connects it to files, hosts and programs.
- `src/main.rs`: Starts the editor with the files or the folder of the command line.
- `src/menu.rs`: Draws the menu bar and right-click menus, and runs what is chosen from them.
- `src/notebook/cells.rs`: Taking over what the extension says about the cells.
- `src/notebook/commands.rs`: What the keys and buttons do: going between cells, running, adding and changing them.
- `src/notebook/drawing.rs`: How cells, what they printed, and the bar above them look.
- `src/notebook.rs`: Shows a notebook: cells with code or words, and what the code has printed and drawn.
- `src/picker.rs`: A field with a list below it, for choosing a command, file, language or line.
- `src/preferences/fonts.rs`: Which installed fonts suit code, and which suit the rest of the window.
- `src/preferences/rows.rs`: The settings that the dialog offers, with their words.
- `src/preferences.rs`: The settings dialog.
- `src/problem.rs`: What is wrong with a text, and how serious messages are.
- `src/search.rs`: Finds text in all files of a folder, away from the window.
- `src/search_panel.rs`: The panel for finding text in all files, with what was found in each of them.
- `src/settings.rs`: Choices that are remembered, in a JSON file that may also be edited by hand.
- `src/shortcuts.rs`: Shortcuts that the user chose for commands, from a JSON file with the names that the menus show:
- `src/ssh/changes.rs`: Creating, renaming, copying and deleting files and folders on a host.
- `src/ssh/config.rs`: What `~/.ssh/config` says about hosts.
- `src/ssh/download.rs`: Downloading files and whole folders from a host, piece by piece, so that their size does not matter.
- `src/ssh/files.rs`: Files and folders on a host: listing, reading and saving.
- `src/ssh/paths.rs`: Paths on hosts, which always have slashes.
- `src/ssh/session.rs`: A shell on the host that stays and answers one question after the other.
- `src/ssh/tests.rs`: Files and logins on a stand-in for a host, which runs the commands on this computer.
- `src/ssh.rs`: Files on other computers, through the `ssh` program.
- `src/terminal/clipboard.rs`: Copying from the terminal and pasting into it, by keyboard, mouse and menu.
- `src/terminal/colors.rs`: The colors of the terminal, from the theme.
- `src/terminal/element.rs`: Drawing the grid of letters.
- `src/terminal/keys.rs`: What programs in the terminal get for each key.
- `src/terminal/typing.rs`: What the system's input methods need.
- `src/terminal.rs`: A terminal running the user's shell.
- `src/theme/own.rs`: This editor's own themes.
- `src/theme.rs`: Fonts, and the colors of the chosen theme.
- `src/themes.rs`: The color themes of VS Code.
- `src/tree/root.rs`: The folder that the tree shows, here or on a host, and changing the files in it.
- `src/tree.rs`: The files of the opened folder, beside the text.
- `src/unsaved.rs`: The question about unsaved changes, asked once for all files that are about to be closed.
- `src/viewer/boards.rs`: Pages with lists and buttons, which an extension describes and the editor draws.
- `src/viewer/forms.rs`: Forms and notebooks, which an extension describes and the editor draws.
- `src/viewer/message.rs`: What is in the place of a file that cannot be shown: the reason, and a button that may help.
- `src/viewer/mouse.rs`: What the mouse does.
- `src/viewer/pages.rs`: Pages under each other: scrolling, zooming, and which parts are drawn how sharply.
- `src/viewer/playing.rs`: Moving pictures and videos.
- `src/viewer/program.rs`: Programs with controls of their own: showing their picture, and passing on the keys and the mouse.
- `src/viewer/solid.rs`: Things in space: turning, choosing, steps, and the legend.
- `src/viewer/text.rs`: The text on pages: finding, selecting and copying it.
- `src/viewer.rs`: Shows a file that is not text, page by page, with an extension that can draw it.
- `src/workspace/actions.rs`: What each command does, and when it can be used.
- `src/workspace/address.rs`: Choosing a file or folder on a host by its address, with what is there offered while it is typed.
- `src/workspace/assistant/chat.rs`: Asking questions, and what goes along with them.
- `src/workspace/assistant/edit.rs`: Edits by a model, which wait for Keep or Undo.
- `src/workspace/assistant/models.rs`: Which models there are, and which one is chosen.
- `src/workspace/assistant/panel.rs`: The panel beside the text.
- `src/workspace/assistant.rs`: Questions to a language model beside the text, and edits by it inside the text.
- `src/workspace/auto_save.rs`: Saving without being asked to, if the settings want that.
- `src/workspace/closing.rs`: Closing tabs and the window, without losing what was not saved.
- `src/workspace/copies.rs`: Copies of files on hosts, and sending back what a program such as AtomForge saves beside them.
- `src/workspace/data.rs`: Where the editor keeps its own files.
- `src/workspace/downloads.rs`: Downloads from hosts: asking where to, showing how far they are, and stopping them.
- `src/workspace/extensions.rs`: The list of extensions, adding and removing them, and the tabs that they show files in.
- `src/workspace/find.rs`: Find and replace in the active tab.
- `src/workspace/folder.rs`: Opening a folder, on this computer or on the host, and the file tree that shows it.
- `src/workspace/form_files.rs`: Keeps the form of an extension and the tabs with the texts of its files together.
- `src/workspace/frame.rs`: The title bar buttons and edges of the window, on systems that leave them to the program, such as GNOME on Wayland.
- `src/workspace/git.rs`: What Git knows, in the window: marks in texts and in the tree, the branch, and tabs with what has changed.
- `src/workspace/lists.rs`: Lists to choose from: files, commands, lines and languages.
- `src/workspace/notices.rs`: Messages at the lower right, with a button for what can be done.
- `src/workspace/opening.rs`: Opening files of this computer, and remembering them.
- `src/workspace/options.rs`: The settings: using, changing and remembering them, and the dialog.
- `src/workspace/panels.rs`: The terminals below the text.
- `src/workspace/path_bar.rs`: The bar above a text: the folders that its file is in, and what the cursor is in.
- `src/workspace/previews.rs`: Which extensions can show the active text in another way, and showing it with one of them.
- `src/workspace/recovery.rs`: Keeps texts that are not saved, so that they come back after a crash or a power failure.
- `src/workspace/remote.rs`: Working on another computer: its files in tabs, its folders in the lists, its shell in the terminal.
- `src/workspace/repository.rs`: The page about the repository of the folder on the host where it is published, such as GitHub.
- `src/workspace/saving.rs`: Saving texts here and on hosts, and going back to what was saved.
- `src/workspace/searching.rs`: Finding text in all files of the folder, and going to what was found.
- `src/workspace/session.rs`: Remembers which files and folder are open, and opens them again at the next start.
- `src/workspace/shortcuts.rs`: Changing the shortcuts of commands, from a list or in the file with them.
- `src/workspace/split.rs`: Several files at once: how the space for them is divided, and dragging tabs and files into it.
- `src/workspace/start.rs`: What an empty new file shows until something is typed.
- `src/workspace/status_bar.rs`: The bar at the bottom.
- `src/workspace/tabs.rs`: Tabs: adding, showing, moving, and what is in each of them.
- `src/workspace/tree_files.rs`: What the menu of the file tree does: creating, renaming, copying, moving and deleting files, here, on hosts and between them.
- `src/workspace/zen.rs`: Zen Mode: only the text, in the middle of the window.
- `src/workspace.rs`: The window: open files in tabs, and their status.
- `tests/dialogs.rs`: Everything that asks something: file dialogs and questions about unsaved changes.
- `tests/window/assistant.rs`: Asking a model and editing with it, with a stand-in for its server.
- `tests/window/commands.rs`: Menus, shortcuts and lists.
- `tests/window/editing.rs`: Typing, selecting, the mouse and files on disk.
- `tests/window/finding.rs`: Finding and replacing.
- `tests/window/folders.rs`: The file tree.
- `tests/window/folding.rs`: Blocks that are folded: what is hidden, how the cursor goes over it, and what opens it again.
- `tests/window/git.rs`: What has changed since the last commit, with the real `git`.
- `tests/window/helping.rs`: What the editor does by itself while typing and saving, and what it shows besides the text.
- `tests/window/hosts.rs`: Files, terminals and saved logins on other computers, with a stand-in for `ssh`.
- `tests/window/large.rs`: Large texts, which are worked on in the background while the window can be used.
- `tests/window/looks.rs`: Colors, themes, zoom and the settings dialog.
- `tests/window/main.rs`: Drives the real window without a display.
- `tests/window/orientation.rs`: What helps to find one's way: the minimap, the headers of blocks, the bar with the path, Zen Mode, the status bar, and what was open last time.
- `tests/window/recovery.rs`: Text that was not saved when the editor crashed.
- `tests/window/searching.rs`: Finding text in all files of the folder.
- `tests/window/shortcuts.rs`: Shortcuts that the user chose, from the list and from the file.
- `tests/window/speed.rs`: How long frames take.
- `tests/window/tabs.rs`: Tabs, split views, and the questions before closing.
- `tests/window/terminal.rs`: Shells in the terminal panel.

## crates/atomforge

- `src/cell.rs`: Cell matrices, fractional coordinates and minimum images (the C++ math/StructureMath.h, in double precision).
- `src/cif/symmetry.rs`: Symmetry: operations, space groups, and the atoms that follow from them.
- `src/cif/syntax.rs`: The words, items and loops of a CIF file.
- `src/cif.rs`: CIF 1.1 / CIF 2 / magnetic CIF (the C++ readCif): data blocks, items and loops; the first block with atom sites, its cell, its symmetry operations (listed, or from the Hall symbol, H-M name or number via spglib's table) and the symmetry images of each site.
- `src/element_tables.rs`: Generated by tools/gen_elements.py from tests/golden/elements.json (the C++ util/ElementData and util/ElementColourSchemes tables).
- `src/elements.rs`: Element symbols, names, covalent radii, masses and colours (the C++ util/ElementData and util/ElementColourSchemes).
- `src/format.rs`: Reading numbers as C does.
- `src/lammps.rs`: LAMMPS data files (read_data; the C++ readLammpsData): box with tilts, Masses (with element labels after '#'), Atom Type Labels, Atoms in the atomic, charge, molecular or full style, Velocities.
- `src/lib.rs`: Readers for structure files from AtomForge (<https://github.com/albert-hzbn/AtomForge>, commit 3bf62cb), without what only AtomForge needs.
- `src/molecular.rs`: Molecular formats the C++ read and wrote through Open Babel, now native: PDB (with the CRYST1 cell), MDL MOL/SDF (V2000 and V3000; the first record), Tripos MOL2 and Gaussian input (GJF, Cartesian with Tv lattice vectors).
- `src/occupancy.rs`: Wrapping atoms into the cell and resolving partially occupied sites (the C++ wrapAtomsIntoPrimaryCell and resolvePartialOccupancy).
- `src/poscar.rs`: VASP POSCAR/CONTCAR (the C++ readPoscar): scale (negative = volume, three = per axis), lattice, VASP 5 element line or VASP 4 title species, counts, selective dynamics and Direct or Cartesian coordinates.
- `src/simulation/castep.rs`: CASTEP `.cell` files.
- `src/simulation/espresso.rs`: Input of Quantum ESPRESSO, with all its ways to give a lattice.
- `src/simulation.rs`: Inputs of simulation codes (the C++ io/SimulationFormats): Quantum ESPRESSO pw.x (pwi), CASTEP .cell, DFTB+ .gen, XCrySDen .xsf (read and write) and a CP2K &SUBSYS section (written).
- `src/spacegroups.rs`: spglib's space-group database (530 Hall settings) as exported by tools/golden/spglib_table.cpp: names, setting choices and symmetry operations in spglib's order, for reading CIF files that give a space group without listing its operations.
- `src/structure.rs`: The atomic structure (the C++ model/Structure.h): atoms with per-atom metadata, an optional unit cell with periodicity, and optional per-atom arrays from builders and analyses.
- `src/text.rs`: Reading text as the C++ readers do: std::getline lines, istream words, and the strtod / std::stod / std::stoll conversions with their prefix rules.
- `src/trajectory.rs`: Trajectories (the C++ io/Trajectory): LAMMPS dump frames (element or type columns, Cartesian or scaled positions, orthogonal or triclinic boxes, atoms sorted by id).
- `src/xyz.rs`: XYZ and extended XYZ (the first frame): count, comment with Lattice, Properties and pbc keys, one line per atom (the C++ readXyz).

## crates/calculation

- `src/controls.rs`: Building the controls of a form, and writing their numbers.
- `src/crystal.rs`: What a structure says about the calculation, and its reciprocal lattice.
- `src/draw/electrons.rs`: Pictures for how the electrons are worked out.
- `src/draw/icons.rs`: Small pictures for the tasks, which are simple enough to be known at a glance.
- `src/draw/levels.rs`: Pictures for how levels are filled, and for the physics.
- `src/draw/motion.rs`: Pictures for how atoms move.
- `src/draw/results.rs`: Pictures for the tasks, and for what is written.
- `src/draw/surroundings.rs`: Pictures for light, vibrations, spin-orbit coupling, charges, and the empty space around a layer.
- `src/draw/zone.rs`: The Brillouin zone with its points.
- `src/draw.rs`: Pictures of what the settings do.
- `src/effort.rs`: How exact, slow and large a calculation gets, compared with the suggested one.
- `src/folder.rs`: The files beside the one that a form is for, on this computer or copied from a host.
- `src/lib.rs`: What the extensions for VASP and Quantum ESPRESSO have in common: the crystal and its k-points, tasks, controls, estimates, and pictures of what settings do.
- `src/points.rs`: K-points: even grids, and lines between special places of the Brillouin zone.
- `src/task.rs`: What a calculation is for, and how good it should be.

## crates/editor

- `src/display.rs`: How a line looks compared with its text, such as tabs that take the space of several letters.
- `src/editor.rs`: Cursors with their selections, typing, deleting and undoing.
- `src/lib.rs`: Editing behaviour: cursors, movement and commands.
- `src/lines.rs`: Commands on whole lines, comments, letter case and brackets.
- `src/motion.rs`: Where cursors go: letters, words, lines and pages.
- `src/pairs.rs`: What typing does besides adding a letter: closing brackets and quotes, and indenting new lines.
- `src/search.rs`: Finding text, also with regular expressions.
- `src/tidy.rs`: Commands that put a text in order: sorting lines, indentation, line breaks, and what saving cleans up.
- `tests/editor.rs`: Typing, moving and commands on lines, written with marks in the text for the cursors.

## crates/extension

- `src/board.rs`: Pages with lists, texts, fields and buttons, for what is not in a file, such as the pull requests of a repository.
- `src/form.rs`: Forms, with which an extension helps to write text files.
- `src/lib.rs`: Extensions add features to the editor.
- `src/manifest.rs`: `extension.json`: what an extension is called, and which files it is for.
- `src/message.rs`: Messages in both directions are a frame: the length of a JSON text and that of the bytes after it, as little-endian 32-bit numbers, then both.
- `src/notebook.rs`: Notebooks: texts and code with what the code has printed and drawn.
- `src/process.rs`: The editor's side: starts the program of an extension, asks it, and ends it.
- `src/program.rs`: Programs with controls of their own.
- `src/serve.rs`: The side of an extension: opens files when the editor asks, each on a thread of its own.
- `src/store.rs`: The folders with extensions: those on offer, and those that were added.

## crates/markdown

- `src/lib.rs`: Takes Markdown apart into blocks that the editor can draw, and formulas into letters that look like them.

## crates/space

- `src/draw.rs`: Every shape is worked out for each sample of the picture that it covers, and the nearest one wins.
- `src/lib.rs`: Draws things in space for extensions: balls and sticks, and surfaces with colors for numbers.
- `src/palette.rs`: Colors for numbers.

## crates/syntax

- `src/kind.rs`: The kinds of text that get a color each, and which grammar scopes belong to them.
- `src/lib.rs`: Colors for the text of programming languages.
- `src/tests.rs`: Colors stay right while a text is changed.

## crates/testing

- `src/extensions.rs`: Tests of extensions, with their real programs.
- `src/input.rs`: Keys and the mouse.
- `src/lib.rs`: Drives the editor's real window without a display: real key bindings, fonts and rendering, and for extensions the real program.
- `src/looking.rs`: What the window shows.
- `src/model.rs`: A stand-in for the server of a language model, and what the assistant shows.
- `tests/structure.rs`: Keeps the project easy to find one's way in: small files that say what they are for, one place for versions, and documents that name what is there.

## crates/text

- `examples/bench.rs`: Measures buffer latency: `cargo run --release -p text --example bench`
- `src/buffer/anchors.rs`: Places that survive edits, and who wrote what.
- `src/buffer/many.rs`: Applying thousands of edits in one pass, since looking up the place of each takes much longer.
- `src/buffer/overlay.rs`: Copies that somebody else edits, and taking their changes over.
- `src/buffer/undo.rs`: Undo and redo, also of single steps while later ones stay.
- `src/buffer.rs`: A text with its log of edits, each by an author.
- `src/fragments.rs`: Which edit each piece of the text came from, also of what was deleted.
- `src/lib.rs`: Text storage with an authored edit log.
- `src/position.rs`: Places as lines and columns, in letters and in UTF-16 units.
- `tests/buffer.rs`: Undo, overlays, anchors and who wrote what, compared with a simple text.

## extensions/atomforge-app

- `eframe/src/audience.rs`: The editor, as who asks for frames and gets them.
- `eframe/src/canvas.rs`: Drawing into memory, and reading what was drawn.
- `eframe/src/input.rs`: What the user does, as the program understands it.
- `eframe/src/lib.rs`: Takes the place of `eframe` when AtomForge is built for the editor: it draws off-screen instead of into a window.
- `eframe/src/run.rs`: Runs the program: it draws when the editor asks, and only does its work when nobody looks.
- `src/main.rs`: Shows AtomForge inside the editor.
- `src/running.rs`: A running AtomForge: starting it, asking it for frames, and letting it end.
- `tests/window.rs`: AtomForge in the window of the editor.

## extensions/espresso-input

- `src/atoms.rs`: The kinds of atoms in an input, and putting another structure into it.
- `src/fields/changes.rs`: What a change in the form does to the input.
- `src/fields/controls.rs`: Building one control of the form, with what is wrong with its value.
- `src/fields/effort.rs`: How exact, slow and large a calculation gets, compared with the suggested one.
- `src/fields/explanations.rs`: What each setting means, in words and with its picture.
- `src/fields/groups.rs`: Which controls there are, in groups, and their usual ranges.
- `src/fields/problems.rs`: What is wrong or risky, for one setting and for all together.
- `src/fields.rs`: The form: its fields, what happens when one changes, and what each one does in plain words.
- `src/input.rs`: The text of an input for pw.x.
- `src/kpoints.rs`: The card with the k-points.
- `src/main.rs`: Writes inputs for pw.x of Quantum ESPRESSO, with pictures of what each setting does.
- `src/pseudo.rs`: Pseudopotentials: which files there are for an element, and what they say about themselves.
- `src/settings/magnets.rs`: Spins: how strong each kind of atoms starts, which way it points, and spin-orbit coupling.
- `src/settings/surroundings.rs`: What a calculation has besides its atoms: a charge, empty space, U, and help for the electrons.
- `src/settings.rs`: What can be set, what is there now, and what is suggested.
- `src/shelf.rs`: Finds the files of pseudopotentials: in the folder that the input names, or in the usual places.
- `src/tests.rs`: What the form does with inputs, from the first one to all its suggestions.
- `tests/window.rs`: Drives the editor's real window with the real extension.

## extensions/github

- `src/desk.rs`: Knows which page is shown, and does what is pressed on it.
- `src/lists.rs`: The lists of pull requests and issues.
- `src/looks.rs`: Turns what GitHub says into words, colors and lines.
- `src/main.rs`: Shows the pull requests, issues and Actions of a repository on GitHub.
- `src/new.rs`: Writing a new pull request or issue.
- `src/repository.rs`: Finds out which repository on GitHub a folder belongs to.
- `src/run.rs`: Runs `gh` and `git`, and says in plain words what went wrong.
- `src/runs.rs`: What GitHub's Actions have run, and why something failed.
- `src/talk.rs`: One pull request or issue, with what people say about it.
- `tests/window.rs`: Drives the editor's real window with the real extension, and a stand-in for GitHub's program `gh`.

## extensions/image-viewer

- `src/decode.rs`: Reads images of all kinds.
- `src/draw.rs`: Draws an image in the size that the editor wants.
- `src/main.rs`: Shows images in the editor.
- `tests/viewer.rs`: Talks to the program in the way the editor does.
- `tests/window.rs`: Drives the editor's real window with the real extension.

## extensions/mesh-viewer

- `src/cells.rs`: The shapes that cells have: their sides, and the tetrahedra that they can be cut into.
- `src/data.rs`: Numbers as VTK writes them: as text, as bytes, in base64, and compressed.
- `src/files.rs`: Which files belong to the one that was opened: its parts, and the other steps of the simulation.
- `src/legacy.rs`: Files that end in `.vtk`: lines with keywords, and numbers as text or bytes after them.
- `src/main.rs`: Shows what simulations write for VTK: finite elements, phase fields, flows and particles.
- `src/mesh.rs`: What a file of a simulation has: points, cells between them, and numbers on both.
- `src/scene/drawing.rs`: Puts together what is drawn: the surface or a cut, its colors, and how the points are moved.
- `src/scene/shape.rs`: The triangles of one part of a mesh, and what gives their colors.
- `src/scene.rs`: What of a mesh is drawn: which numbers give its colors, in which style, and how far its points are moved.
- `src/skin.rs`: What can be seen of a mesh: its outside, its edges, and cuts through it.
- `src/tests.rs`: Reads files that VTK wrote, and compares them with what VTK itself says about them.
- `src/xml.rs`: The newer files, in XML, with numbers inside of it or behind it.
- `tests/window.rs`: Drives the editor's real window with the real extension.

## extensions/notebook

- `src/book.rs`: The file of a notebook, version 4 of the format.
- `src/desk.rs`: A notebook that is open: does what the user wants, and talks to the program that runs its code.
- `src/main.rs`: Shows Jupyter notebooks, lets the user change them, and runs their Python code.
- `src/tests.rs`: Changing notebooks without a Python.
- `tests/window.rs`: Drives the editor's real window with the real extension and a real Python.

## extensions/pdf-reader

- `src/main.rs`: Shows PDF files in the editor.
- `src/text.rs`: The text of a page.
- `tests/common/mod.rs`: Makes PDF files for the tests.
- `tests/reader.rs`: Talks to the program in the way the editor does.
- `tests/window.rs`: Drives the editor's real window with the real extension, from adding it to removing it.

## extensions/structure-viewer

- `src/main.rs`: Shows crystals and molecules in space: what programs for quantum chemistry and molecular dynamics read and write, and what databases give.
- `src/model.rs`: Makes a picture in space of a structure.
- `src/programs/molecules.rs`: Programs for molecules: Gaussian, ORCA, NWChem, Q-Chem, GAMESS, Turbomole, Molden and cube files.
- `src/programs/solids.rs`: Programs for solids: Quantum ESPRESSO, FHI-aims, CP2K, SIESTA, ABINIT and GROMACS.
- `src/programs/vasp.rs`: VASP: POSCAR heads, XDATCAR, OUTCAR and vasprun.xml.
- `src/programs.rs`: What programs for quantum chemistry and molecular dynamics write and read, besides the formats that AtomForge knows.
- `src/read.rs`: Finds out what kind of file it is, by its name and then by what is in it.
- `src/rows.rs`: Reading lines with numbers and atoms, which most formats have in one form or another.
- `src/samples.rs`: Short files of each kind, as the programs write them.
- `src/zmatrix.rs`: Molecules given as distances and angles between their atoms.
- `tests/window.rs`: Drives the editor's real window with the real extension.

## extensions/vasp-input

- `src/fields/changes.rs`: What a change in the form does to the files.
- `src/fields/controls.rs`: Building one control of the form, with what is wrong with its value and what would be better.
- `src/fields/effort.rs`: How exact, slow and large a calculation gets, compared with the suggested one.
- `src/fields/explanations.rs`: What each setting means, in words and with its picture.
- `src/fields/groups.rs`: Which controls there are, in groups, and their usual ranges.
- `src/fields/problems.rs`: What is wrong or risky, for one setting and for all together.
- `src/fields.rs`: The form: its fields, what happens when one changes, and what each one does in plain words.
- `src/incar.rs`: The text of an INCAR.
- `src/kpoints.rs`: The text of a KPOINTS file.
- `src/main.rs`: Writes the input files of VASP, INCAR and KPOINTS, with pictures of what each setting does.
- `src/poscar.rs`: The text of a POSCAR: reading it, and making one from another file with a structure.
- `src/potcar.rs`: What a POTCAR says about each kind of atom.
- `src/settings/magnets.rs`: Spins, the moments at the start, and spin-orbit coupling.
- `src/settings/surroundings.rs`: What a calculation has besides its atoms: a charge, empty space, heat, U, and help for the electrons.
- `src/settings.rs`: What can be set, what is there now, and what is suggested.
- `src/tests.rs`: What the form does with the files, from the first ones to all its suggestions.
- `tests/window.rs`: Drives the editor's real window with the real extension.

## extensions/video-player

- `src/container.rs`: Finds the tracks of a video file, and their packets.
- `src/draw.rs`: Turns a picture of a video into the colors and size that the editor wants.
- `src/main.rs`: Plays videos in the editor.
- `src/player.rs`: Plays a video: one thread makes pictures, another one sound, and the sound sets the time.
- `src/sound.rs`: Decodes the sound of a video.
- `src/source.rs`: Turns the packets of a video into pictures.
- `src/speaker.rs`: Where sound goes.
- `tests/player.rs`: Talks to the program in the way the editor does.
- `tests/window.rs`: Drives the editor's real window with the real extension.
