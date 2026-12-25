//! AtomForge in the window of the editor. Most of this needs the real one: `tools/extensions/atomforge.sh target/debug`.

use std::{path::PathBuf, sync::Once};

use gpui::PlatformInput;
use testing::{Extension, Test, is_running};

const EXTENSION: Extension = Extension {
    id: "atomforge-app",
    program: env!("CARGO_BIN_EXE_atomforge-app"),
    manifest: include_str!("../extension.json"),
};

fn package() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/atomforge/package/AtomForge")
        .canonicalize()
        .unwrap()
}

/// A window with this extension, and AtomForge inside it.
fn with_atomforge(name: &str) -> Test {
    // What AtomForge remembers about the user must not change here.
    static HOME: Once = Once::new();
    HOME.call_once(|| {
        let home = std::env::temp_dir().join("tintwell-atomforge-home");
        std::fs::create_dir_all(&home).unwrap();
        // SAFETY: tests begin with this, before they start anything that looks at it.
        unsafe { std::env::set_var("HOME", home) };
    });
    let t = EXTENSION.added(name);
    let beside = t.folder.join("added/atomforge-app/atomforge");
    std::os::unix::fs::symlink(package(), beside).unwrap();
    t
}

/// The same with an example of AtomForge open in it.
fn with_example(name: &str, file: &str) -> Test {
    let mut t = with_atomforge(name);
    std::fs::copy(package().join("examples").join(file), t.folder.join(file)).unwrap();
    t.open(file);
    t.keys("ctrl-shift-v");
    t.wait_for_pages();
    settle(&mut t);
    t
}

/// Waits until AtomForge has shown what came of the last keys and clicks, however slow it is.
fn settle(t: &mut Test) {
    let start = std::time::Instant::now();
    let frames = |t: &mut Test| t.view(|v| v.frames()).flatten();
    let (mut last, mut new) = (frames(t), 0);
    t.wait("a moment", |t| {
        let now = frames(t);
        new += usize::from(now != last);
        last = now;
        // One may have been on its way before, the next gets the keys, and the one after it shows what they did.
        // A hidden or closed AtomForge makes none.
        start.elapsed().as_millis() > 700 && (new >= 3 || now.is_none())
    });
}

fn is_unsaved(t: &mut Test) -> bool {
    t.titles().last().unwrap().ends_with('•')
}

/// Drags the mouse over the structure. `pause` is how many milliseconds pass between its steps.
fn turn(t: &mut Test, pause: u128) {
    let (button, modifiers) = (gpui::MouseButton::Left, gpui::Modifiers::default());
    let place =
        |step: usize| gpui::point(gpui::px(450. + step as f32 * 12.), gpui::px(400. + step as f32 * 7.));
    let position = place(0);
    t.event(PlatformInput::MouseDown(gpui::MouseDownEvent {
        button,
        position,
        modifiers,
        click_count: 1,
        first_mouse: false,
    }));
    for step in 1..8 {
        let position = place(step);
        t.event(PlatformInput::MouseMove(gpui::MouseMoveEvent {
            position,
            pressed_button: Some(button),
            modifiers,
        }));
        let start = std::time::Instant::now();
        t.wait("a frame", |_| start.elapsed().as_millis() >= pause);
    }
    t.event(PlatformInput::MouseUp(gpui::MouseUpEvent {
        button,
        position: place(7),
        modifiers,
        click_count: 1,
    }));
    // Away from the atoms, whose names would come up.
    let position = gpui::point(gpui::px(700.), gpui::px(330.));
    t.event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position, pressed_button: None, modifiers }));
    settle(t);
}

/// The structure, without the messages in the corner that go away.
fn structure(t: &mut Test) -> image::RgbaImage {
    let picture = t.screenshot();
    let scale = picture.width() / 900;
    image::imageops::crop_imm(&picture, 200 * scale, 270 * scale, 500 * scale, 300 * scale).to_image()
}

fn differ(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    a.pixels().zip(b.pixels()).filter(|(a, b)| a != b).count()
}

/// Finds a command in the list of AtomForge, and runs it.
fn run(t: &mut Test, command: &str) {
    t.press_key("ctrl-k");
    settle(t);
    t.type_text(command);
    settle(t);
    t.press_key("enter");
    settle(t);
}

/// The AtomForge that this extension has started.
fn atomforge_of(extension: u32) -> Option<u32> {
    let children = std::fs::read_to_string(format!("/proc/{extension}/task/{extension}/children"));
    let mut all = children.unwrap_or_default();
    // Any of its threads may have started it.
    for thread in std::fs::read_dir(format!("/proc/{extension}/task")).unwrap().flatten() {
        all += &std::fs::read_to_string(thread.path().join("children")).unwrap_or_default();
    }
    all.split_whitespace().next().and_then(|id| id.parse().ok())
}

/// The atoms in a CIF file.
fn atoms(t: &Test, file: &str) -> usize {
    atoms_in(&t.folder.join(file))
}

fn atoms_in(file: &std::path::Path) -> usize {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().filter(|line| line.split_whitespace().nth(1) == Some("Cu")).count()
}

#[test]
fn it_says_so_if_atomforge_was_not_built_in() {
    let mut t = EXTENSION.with("atomforge-missing", "new.afproject", b"");
    t.wait("a message", |t| t.view(|v| v.problem()).flatten().is_some());
    let problem = t.view(|v| v.problem()).flatten().unwrap();
    assert!(problem.contains("was not built into this extension"), "{problem}");
}

#[test]
#[ignore = "needs AtomForge"]
fn keys_edit_the_structure_and_closing_asks_about_it() {
    let mut t = with_example("atomforge-edit", "cu_fcc.cif");
    assert_eq!(atoms(&t, "cu_fcc.cif"), 4);
    // The mouse chooses the atom in the middle.
    t.click_at(450., 425.);
    settle(&mut t);
    assert!(!is_unsaved(&mut t));
    t.press_key("delete");
    t.wait("the change", is_unsaved);
    t.screenshot();

    // Closing asks, and stays when that is cancelled.
    t.keys("ctrl-shift-p");
    t.type_text("Close Tab");
    t.keys("enter");
    assert!(t.work(|w, _| w.question().is_some()));
    t.screenshot();
    t.keys("escape");
    assert_eq!(t.titles().len(), 3);

    t.press_key("ctrl-z");
    t.wait("undo", |t| !is_unsaved(t));
    t.press_key("ctrl-y");
    t.wait("redo", is_unsaved);
    t.press_key("ctrl-s");
    t.wait("saving", |t| !is_unsaved(t));
    assert_eq!(atoms(&t, "cu_fcc.cif"), 3);
    // Its own file does not make it start again, which would lose what can be undone.
    let extension = t.process();
    let atomforge = atomforge_of(extension).unwrap();
    t.keys("ctrl-pageup ctrl-pagedown");
    t.wait_for_pages();
    settle(&mut t);
    assert_eq!(atomforge_of(t.process()), Some(atomforge));

    // Closing with "Save" writes the file first.
    t.press_key("ctrl-z");
    t.wait("undo after saving", is_unsaved);
    t.keys("ctrl-shift-p");
    t.type_text("Close Tab");
    t.keys("enter");
    assert!(t.work(|w, _| w.question().is_some()));
    t.keys("enter");
    t.wait("the end of AtomForge", |_| !is_running(atomforge) && !is_running(extension));
    assert_eq!(t.titles().len(), 2);
    assert_eq!(atoms(&t, "cu_fcc.cif"), 4);
}

#[test]
#[ignore = "needs AtomForge"]
fn the_mouse_turns_the_view_and_opens_menus() {
    let mut t = with_example("atomforge-mouse", "cu_ni_alloy.cif");
    let first = structure(&mut t);
    turn(&mut t, 60);
    let turned = structure(&mut t);
    let pixels = differ(&first, &turned);
    assert!(pixels > 20_000, "a slow drag changed {pixels} pixels");
    // All of it comes in one frame, as on slow computers.
    turn(&mut t, 0);
    let quickly = structure(&mut t);
    let pixels = differ(&turned, &quickly);
    assert!(pixels > 20_000, "a quick drag changed {pixels} pixels");
    t.wheel((450., 400.), 120., false);
    settle(&mut t);
    let zoomed = structure(&mut t);
    assert!(differ(&quickly, &zoomed) > 20_000);
    t.click_at(98., 86.);
    settle(&mut t);
    assert!(differ(&zoomed, &structure(&mut t)) > 2_000, "the menu");
    t.press_key("escape");
}

#[test]
#[ignore = "needs AtomForge"]
fn a_hidden_tab_rests_and_comes_back_as_it_was() {
    let mut t = with_example("atomforge-hidden", "cu_fcc.cif");
    let first = structure(&mut t);
    turn(&mut t, 60);
    let before = structure(&mut t);
    assert!(differ(&first, &before) > 20_000);
    t.keys("ctrl-pageup");
    assert_eq!(t.view(|v| v.pictures()), None);
    settle(&mut t);
    t.keys("ctrl-pagedown");
    t.wait_for_pages();
    settle(&mut t);
    let differ = differ(&before, &structure(&mut t));
    assert!(differ < 2000, "{differ} pixels differ");
}

#[test]
#[ignore = "needs AtomForge"]
fn texts_go_through_the_clipboard_both_ways() {
    let mut t = with_example("atomforge-clipboard", "cu_fcc.cif");
    // Its list of commands has a field to type in.
    t.press_key("ctrl-k");
    settle(&mut t);
    t.type_text("bulk é");
    t.set_clipboard("pasted");
    t.press_key("ctrl-v");
    t.press_key("ctrl-a");
    settle(&mut t);
    t.screenshot();
    t.press_key("ctrl-c");
    t.wait("the copy", |t| t.clipboard() == "bulk épasted");
}

#[test]
#[ignore = "needs AtomForge"]
fn volumes_open_in_the_electronic_workspace() {
    let mut t = with_atomforge("atomforge-volume");
    let file = package().join("../../AtomForge-3bf62cb71801b3b6e2fb29e919935cfe7852d3c9");
    std::fs::copy(file.join("rust/tests/fixtures/electronic/CHGCAR"), t.folder.join("CHGCAR")).unwrap();
    t.open("CHGCAR");
    t.keys("ctrl-shift-v");
    t.wait_for_pages();
    settle(&mut t);
    t.screenshot();
    // Its window covers what would be empty without it.
    let workspace = structure(&mut t);
    t.click_at(868., 104.);
    settle(&mut t);
    assert!(differ(&workspace, &structure(&mut t)) > 20_000);
}

#[test]
#[ignore = "needs AtomForge"]
fn trajectories_of_vasp_open_in_the_playback() {
    let mut t = with_atomforge("atomforge-steps");
    let file = package().join("../../AtomForge-3bf62cb71801b3b6e2fb29e919935cfe7852d3c9");
    std::fs::copy(file.join("rust/tests/fixtures/science/XDATCAR"), t.folder.join("XDATCAR")).unwrap();
    t.open("XDATCAR");
    t.keys("ctrl-shift-v");
    t.wait_for_pages();
    settle(&mut t);
    // The bar is full at the last of its two frames.
    let is_full = |t: &mut Test| {
        let picture = t.screenshot();
        let scale = picture.width() / 900;
        let [red, _, blue, _] = picture.get_pixel(650 * scale, 171 * scale).0;
        blue > red.saturating_add(50)
    };
    assert!(!is_full(&mut t));
    t.click_at(488., 133.);
    settle(&mut t);
    assert!(is_full(&mut t), "the last frame");
}

#[test]
#[ignore = "needs AtomForge"]
fn it_can_look_like_the_editor() {
    let mut t = with_example("atomforge-theme", "cu_fcc.cif");
    let light = |t: &mut Test| {
        let picture = t.screenshot();
        let bars = image::imageops::crop_imm(&picture, picture.width() / 2, 130, 200, 10).to_image();
        bars.pixels().map(|pixel| pixel.0[..3].iter().map(|c| *c as usize).sum::<usize>()).sum::<usize>()
    };
    run(&mut t, "match the system theme");
    let dark = light(&mut t);
    app::theme::set_current(app::theme::find("Light Modern").unwrap());
    settle(&mut t);
    let bright = light(&mut t);
    assert!(bright > dark * 3, "{bright} after {dark}");
}

#[test]
#[ignore = "needs AtomForge"]
fn projects_are_saved_and_opened_again() {
    let mut t = with_example("atomforge-project", "cu_fcc.cif");
    run(&mut t, "save project");
    // The button of its own dialog.
    t.click_at(743., 606.);
    t.wait("the project", |t| t.folder.join("project.afproject").exists());
    settle(&mut t);
    t.open("project.afproject");
    t.wait_for_pages();
    settle(&mut t);
    let project = structure(&mut t);
    // A new file is an empty project, and is only there when it was saved.
    t.keys("ctrl-shift-p");
    t.type_text("New from Extension");
    t.keys("enter enter");
    t.wait_for_pages();
    settle(&mut t);
    assert_eq!(t.titles().last().unwrap(), "Untitled.afproject");
    assert!(differ(&project, &structure(&mut t)) > 20_000);
    assert!(!t.folder.join("Untitled.afproject").exists());
}

#[test]
#[ignore = "needs AtomForge"]
fn quitting_atomforge_closes_its_tab() {
    let mut t = with_example("atomforge-quit", "cu_fcc.cif");
    let extension = t.process();
    run(&mut t, "quit");
    t.wait("the end", |t| t.titles().len() == 2);
    t.wait("the process", |_| !is_running(extension));
}

#[test]
#[ignore = "needs AtomForge, and the PDF Reader from tools/extensions/build.sh dev"]
fn its_manual_opens_in_the_editor() {
    let mut t = with_example("atomforge-manual", "cu_fcc.cif");
    let reader = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/extensions/pdf-reader");
    assert!(reader.exists(), "run tools/extensions/build.sh dev first");
    t.change(|w, window, cx| w.add_extension_from(reader, window, cx));
    t.wait("the PDF Reader", |t| t.notices().iter().any(|notice| notice.contains("PDF Reader was added")));
    run(&mut t, "manual");
    t.wait("the manual", |t| t.titles().last().unwrap() == "AtomForge-manual.pdf");
    t.wait_for_pages();
    assert!(t.view(|v| v.page_count()).unwrap() > 20);
    t.screenshot();
}

/// Connects to a stand-in for a host, and opens a file there.
fn open_on_host(t: &mut Test, file: &str) {
    t.keys("ctrl-alt-b");
    t.wait("the host's files", |t| t.browsing());
    let path = t.folder.join(file).canonicalize().unwrap();
    t.type_text(path.to_str().unwrap());
    t.keys("enter");
}

fn with_host(name: &str) -> Test {
    let mut t = with_atomforge(name);
    let host = t.folder.join("host");
    std::fs::create_dir(&host).unwrap();
    std::fs::copy(package().join("examples/cu_fcc.cif"), host.join("cu_fcc.cif")).unwrap();
    // A server on this computer, which logs in without questions, can take the place of the stand-in.
    let stand_in = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../crates/app/tests/fixtures/ssh");
    let ssh = std::env::var_os("SSH_PROGRAM").map_or(stand_in, PathBuf::from);
    t.change(|w, _, _| w.use_ssh(ssh, "/dev/null".into()));
    t.keys("ctrl-alt-o");
    t.type_text(&std::env::var("SSH_HOST").unwrap_or("box".into()));
    t.keys("enter");
    t.wait("the host", |t| t.browsing());
    t.keys("escape");
    open_on_host(&mut t, "host/cu_fcc.cif");
    t.wait("the text", |t| t.titles().last().unwrap() == "cu_fcc.cif");
    t.keys("ctrl-shift-v");
    t.wait("AtomForge", |t| t.view(|v| v.is_program()) == Some(true));
    t.wait_for_pages();
    settle(&mut t);
    t
}

fn delete_an_atom(t: &mut Test) {
    t.click_at(450., 425.);
    settle(t);
    t.press_key("delete");
    t.wait("the change", is_unsaved);
}

#[test]
#[ignore = "needs AtomForge"]
fn what_is_saved_goes_back_to_the_host() {
    let mut t = with_host("atomforge-host");
    // New files go there too.
    run(&mut t, "save project");
    t.click_at(743., 606.);
    t.wait("the project", |t| t.folder.join("host/project.afproject").exists());
    settle(&mut t);
    delete_an_atom(&mut t);
    assert_eq!(atoms(&t, "host/cu_fcc.cif"), 4);
    t.press_key("ctrl-s");
    t.wait("saving", |t| !is_unsaved(t));
    assert_eq!(atoms(&t, "host/cu_fcc.cif"), 3, "it is there as soon as the tab says so");
    // Opening it again does not start AtomForge again.
    let extension = t.process();
    let atomforge = atomforge_of(extension);
    t.press_key("ctrl-z");
    t.wait("undo", is_unsaved);
    let last = t.titles().len() - 1;
    t.keys("ctrl-pageup ctrl-shift-v");
    settle(&mut t);
    assert_eq!(t.titles().len(), last + 1);
    assert_eq!(atomforge_of(t.process()), atomforge);
    assert!(is_unsaved(&mut t));
    // Closing with "Save" waits for the host.
    t.keys("ctrl-shift-p");
    t.type_text("Close Tab");
    t.keys("enter");
    assert!(t.work(|w, _| w.question().is_some()));
    t.keys("enter");
    t.wait("the end", |t| t.titles().len() == last);
    assert_eq!(atoms(&t, "host/cu_fcc.cif"), 4);
}

#[test]
#[ignore = "needs AtomForge"]
fn its_dialogs_open_other_files_of_the_host() {
    let mut t = with_host("atomforge-dialog");
    let host = t.folder.canonicalize().unwrap().join("host");
    // Folders are often links on hosts.
    let far = t.folder.join("far");
    std::fs::create_dir(&far).unwrap();
    std::fs::copy(package().join("examples/cu_fcc.cif"), far.join("other.cif")).unwrap();
    std::os::unix::fs::symlink(far.canonicalize().unwrap(), host.join("linked")).unwrap();
    std::fs::write(host.join("beside.cif"), "").unwrap();

    t.press_key("ctrl-o");
    settle(&mut t);
    t.screenshot();
    let copy = t.work(|w, cx| w.viewer().unwrap().read(cx).path().to_owned());
    let copy = copy.parent().unwrap().to_owned();
    assert!(copy.ends_with(host.strip_prefix("/").unwrap()), "{copy:?} has the folders of the host");
    assert!(copy.join("beside.cif").is_file(), "it is listed");
    assert!(copy.join("linked").is_dir());
    assert!(!copy.join("linked/other.cif").exists(), "nobody has looked there yet");

    // The first entry is the folder.
    t.click_at(350., 222.);
    settle(&mut t);
    t.screenshot();
    assert_eq!(std::fs::read(copy.join("linked/other.cif")).unwrap(), b"", "it is only listed");
    t.click_at(350., 222.);
    settle(&mut t);
    t.press_key("enter");
    t.click_at(743., 606.);
    settle(&mut t);
    t.screenshot();
    assert_eq!(atoms_in(&copy.join("linked/other.cif")), 4);

    delete_an_atom(&mut t);
    t.press_key("ctrl-s");
    t.wait("saving", |t| !is_unsaved(t));
    assert_eq!(atoms_in(&far.join("other.cif")), 3);
    assert!(host.join("linked").is_symlink(), "the link stays");
    assert_eq!(atoms(&t, "host/cu_fcc.cif"), 4, "and so does the first file");
    // The copies go away with the tab, so they are not offered later.
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let recent = std::fs::read_to_string(home.join(".atomforge_recent_files.txt")).unwrap_or_default();
    assert!(
        !recent.lines().any(|path| copy.parent().is_some_and(|top| path.contains(top.to_str().unwrap())))
    );
}

#[test]
#[ignore = "needs AtomForge"]
fn a_file_gone_from_the_host_costs_no_work() {
    let mut t = with_host("atomforge-lost");
    let host = t.folder.canonicalize().unwrap().join("host");
    std::fs::copy(package().join("examples/cu_fcc.cif"), host.join("beside.cif")).unwrap();
    delete_an_atom(&mut t);
    t.press_key("ctrl-o");
    settle(&mut t);
    // It was there when it was listed.
    std::fs::remove_file(host.join("beside.cif")).unwrap();
    t.click_at(350., 222.);
    settle(&mut t);
    t.click_at(743., 606.);
    settle(&mut t);
    t.screenshot();
    assert_eq!(t.view(|v| v.problem()).flatten(), None, "AtomForge still runs");
    t.press_key("escape");
    settle(&mut t);
    assert!(is_unsaved(&mut t));
    t.press_key("ctrl-s");
    t.wait("saving", |t| !is_unsaved(t));
    assert_eq!(atoms(&t, "host/cu_fcc.cif"), 3);
}

#[test]
#[ignore = "needs AtomForge"]
fn a_file_that_changed_on_the_host_is_not_overwritten() {
    let mut t = with_host("atomforge-conflict");
    delete_an_atom(&mut t);
    let file = t.folder.join("host/cu_fcc.cif");
    std::fs::write(&file, "theirs").unwrap();
    t.press_key("ctrl-s");
    t.wait("the message", |t| t.notices().iter().any(|notice| notice.contains("not saved on the host")));
    settle(&mut t);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "theirs");
    assert!(is_unsaved(&mut t));
    t.screenshot();
    // Closing without saving leaves theirs alone.
    let count = t.titles().len();
    t.keys("ctrl-shift-p");
    t.type_text("Close Tab");
    t.keys("enter ctrl-d");
    t.wait("the end", |t| t.titles().len() < count);
    settle(&mut t);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "theirs");
}
