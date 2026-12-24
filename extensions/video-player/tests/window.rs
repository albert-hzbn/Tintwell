//! Drives the editor's real window with the real extension.
#![cfg(target_os = "linux")]

use app::viewer::Viewer;
use testing::*;

const EXTENSION: Extension = Extension {
    id: "video-player",
    program: env!("CARGO_BIN_EXE_video-player"),
    manifest: include_str!("../extension.json"),
};

fn time(t: &mut Test) -> u32 {
    t.view(Viewer::time).flatten().expect("a video")
}

fn is_playing(t: &mut Test) -> bool {
    t.view(Viewer::is_playing).expect("a viewer")
}

/// The same for 160 × 120 pixels in the middle of the window.
fn picture(t: &mut Test) -> Vec<u8> {
    let image = t.screenshot();
    let scale = image.width() as f32 / 900.;
    let middle = |length: f32, part: f32| ((length - part) / 2. * scale) as u32;
    let size = ((160. * scale) as u32, (120. * scale) as u32);
    image::imageops::crop_imm(&image, middle(900., 160.), middle(700., 120.), size.0, size.1)
        .to_image()
        .into_raw()
}

#[test]
fn adding_it_and_playing() {
    let mut t = EXTENSION.offered("video");
    std::fs::write(t.folder.join("clip.mp4"), include_bytes!("fixtures/h264.mp4")).unwrap();
    t.open("clip.mp4");
    assert_eq!(t.notices(), ["clip.mp4 opens with the extension Video Player"]);
    t.click_button();
    t.wait("the file", |t| t.view(|_| ()).is_some());
    t.wait_for_pages();
    assert_eq!(t.view(Viewer::place).unwrap(), "160 × 120");
    assert!(!is_playing(&mut t) && time(&mut t) == 0);
    let first = picture(&mut t);

    // Without sound, as this runs on people's computers.
    t.keys("m space");
    t.wait("the time", |t| time(t) > 400);
    assert!(is_playing(&mut t));
    assert_ne!(picture(&mut t), first, "it does not move");
    t.keys("space");
    assert!(!is_playing(&mut t));

    // The keys go to the ends, which are less than 5 seconds away, and the bar to any place.
    t.keys("right");
    t.wait("the end", |t| time(t) >= 1900);
    t.keys("left");
    t.wait("the start", |t| time(t) == 0 && picture(t) == first);
    t.drag((450., 660.), (300., 660.), 1);
    // Under load, the answer to where the mouse went down may still be on its way.
    t.wait("the place", |t| (400..1000).contains(&time(t)));
    t.wait("the picture", |t| picture(t) != first);
    // The button on the left plays it to its end.
    t.drag((36., 660.), (36., 660.), 1);
    assert!(is_playing(&mut t));
    t.wait("the end", |t| !is_playing(t));
    assert!(time(&mut t) >= 1900);

    // Zooming is the same as for pictures.
    t.keys("ctrl-=");
    assert_eq!(t.view(Viewer::percent), Some(110));
    t.wheel((450., 300.), 300., false);
    assert!(t.view(Viewer::percent) > Some(150));
    t.keys("ctrl-0");
    assert_eq!(t.view(Viewer::percent), Some(100));
}

#[test]
fn it_pauses_in_the_background() {
    let mut t = EXTENSION.with("background", "clip.webm", include_bytes!("fixtures/vp8.webm"));
    t.wait_for_pages();
    t.keys("m space");
    t.wait("the time", |t| time(t) > 100);
    let viewer = t.work(|w, _| w.viewer().unwrap().clone());
    t.keys("ctrl-pagedown");
    assert!(!t.cx.update(|cx| viewer.read(cx).is_playing()));
    t.keys("ctrl-pagedown");
    t.wait_for_pages();
    assert!(!is_playing(&mut t));
    // It shows up again every time, although nothing has changed.
    for _ in 0..3 {
        t.keys("ctrl-pagedown ctrl-pagedown");
        t.wait_for_pages();
    }
    let process = t.process();
    t.keys("ctrl-w");
    t.wait("the program to end", |_| !is_running(process));
}
