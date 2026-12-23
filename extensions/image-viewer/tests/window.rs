//! Drives the editor's real window with the real extension.
#![cfg(target_os = "linux")]

#[path = "../../../tools/extensions/testing.rs"]
mod testing;

use app::viewer::Viewer;
use testing::*;

const EXTENSION: (&str, &str, &str) =
    ("image-viewer", env!("CARGO_BIN_EXE_image-viewer"), include_str!("../extension.json"));

fn has(color: [u8; 3]) -> impl Fn([u8; 4]) -> bool {
    move |p| (0..3).all(|i| p[i].abs_diff(color[i]) < 15)
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

fn place(t: &mut Test) -> String {
    t.view(|v| format!("{}  {}%", v.place(), v.percent())).expect("a viewer")
}

#[test]
fn adding_it_and_looking_around() {
    let mut t = Test::new("image");
    std::fs::write(t.folder.join("photo.png"), include_bytes!("fixtures/a.png")).unwrap();
    t.open("photo.png");
    assert_eq!(t.notices(), ["photo.png opens with the extension Image Viewer"]);
    t.click_button();
    t.wait("the file", |t| t.view(|_| ()).is_some());
    t.wait_for_pages();
    // In its real size, in the middle.
    assert_eq!(place(&mut t), "120 × 80  100%");
    let image = t.screenshot();
    let scale = image.width() as f32 / 900.;
    let red: Vec<_> = image.enumerate_pixels().filter(|(_, _, p)| has(RED)(p.0)).collect();
    let (left, top) = (red.iter().map(|p| p.0).min().unwrap(), red.iter().map(|p| p.1).min().unwrap());
    assert!((left as f32 / scale - 390.).abs() < 2., "{left}");
    assert!((top as f32 / scale - 340.).abs() < 30., "{top}");
    let expected = 60. * 40. * scale * scale;
    assert!((red.len() as f32 / expected - 1.).abs() < 0.1, "{} instead of {expected}", red.len());

    // Zooming until only the middle is in view, and dragging the lower right part into it.
    (0..24).for_each(|_| t.keys("ctrl-="));
    t.wait("the larger picture", |t| t.count(has(RED)) > 100_000);
    let before = t.count(has(BLUE));
    t.drag((600., 500.), (600., 150.), 1);
    assert!(t.count(has(BLUE)) > before, "it did not move");
    t.drag((450., 300.), (450., 300.), 2);
    assert!(place(&mut t).ends_with(" 100%"), "{}", place(&mut t));
    t.keys("ctrl-0");
    // Commands for texts have no effect.
    t.keys("ctrl-f ctrl-g ctrl-a ctrl-c ctrl-s x");
    assert!(t.work(|w, _| w.picker().is_none()));
    assert_eq!(place(&mut t), "120 × 80  100%", "a bar for finding would take the focus");
    t.keys("ctrl-=");
    assert_eq!(place(&mut t), "120 × 80  110%");
    t.keys("ctrl-0");
    assert_eq!(t.notices(), [""; 0]);
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt", "photo.png"]);
}

#[test]
fn large_pictures_fit_the_window() {
    let large = image::RgbImage::from_pixel(3000, 1000, image::Rgb(RED));
    let mut content = std::io::Cursor::new(vec![]);
    large.write_to(&mut content, image::ImageFormat::Png).unwrap();
    let mut t = Test::with("large", "large.png", content.get_ref());
    t.wait_for_pages();
    assert_eq!(place(&mut t), "3000 × 1000  30%");
    let scale = t.screenshot().width() as f32 / 900.;
    let red = t.count(has(RED)) as f32 / scale / scale;
    assert!((red / (900. * 300.) - 1.).abs() < 0.02, "{red}");
    // To its real size and back.
    t.drag((450., 300.), (450., 300.), 2);
    assert_eq!(place(&mut t), "3000 × 1000  100%");
    t.drag((450., 300.), (450., 300.), 2);
    assert_eq!(place(&mut t), "3000 × 1000  30%");
}

#[test]
fn zooming_with_mouse_and_buttons() {
    // The lower right quarter is blue.
    let quarters =
        image::RgbImage::from_fn(800, 500, |x, y| image::Rgb(if x >= 400 && y >= 250 { BLUE } else { RED }));
    let mut content = std::io::Cursor::new(vec![]);
    quarters.write_to(&mut content, image::ImageFormat::Png).unwrap();
    let mut t = Test::with("zoom", "quarters.png", content.get_ref());
    t.wait_for_pages();
    assert_eq!(place(&mut t), "800 × 500  100%");
    // What is under the mouse stays there, so only blue is left.
    (0..20).for_each(|_| t.wheel((750., 550.), 100., false));
    assert!(t.view(Viewer::percent) > Some(1000), "{}", place(&mut t));
    t.wait("the large picture", |t| t.count(has(RED)) == 0 && t.count(has(BLUE)) > 100_000);
    (0..20).for_each(|_| t.wheel((750., 550.), -100., true));
    assert_eq!(place(&mut t), "800 × 500  100%");
    // The number pad, and the buttons below.
    t.keys("ctrl-add ctrl-add");
    assert_eq!(place(&mut t), "800 × 500  121%");
    t.keys("ctrl-subtract ctrl--");
    assert_eq!(place(&mut t), "800 × 500  100%");
    let (larger, fit, smaller) = ((881., 688.), (850., 688.), (816., 688.));
    t.drag(larger, larger, 1);
    assert_eq!(place(&mut t), "800 × 500  110%");
    t.drag(fit, fit, 1);
    assert_eq!(place(&mut t), "800 × 500  100%");
    t.drag(smaller, smaller, 1);
    assert_eq!(place(&mut t), "800 × 500  91%");
}

#[test]
fn moving_pictures_move_only_in_view() {
    let mut t = Test::with("moving", "moving.gif", include_bytes!("fixtures/moving.gif"));
    t.wait_for_pages();
    for (frame, color) in [(1, GREEN), (2, BLUE), (0, RED), (1, GREEN)] {
        t.wait("the next frame", |t| t.view(Viewer::frame) == Some(frame));
        assert!(t.count(has(color)) > 1000, "frame {frame}");
    }
    // In another tab it stands still, and goes on afterwards.
    let viewer = t.work(|w, _| w.viewer().unwrap().clone());
    t.keys("ctrl-pagedown");
    let frame = t.cx.update(|cx| viewer.read(cx).frame());
    for _ in 0..100 {
        t.cx.advance_clock(std::time::Duration::from_millis(20));
        t.draw();
    }
    assert_eq!(t.cx.update(|cx| viewer.read(cx).frame()), frame);
    t.keys("ctrl-pagedown");
    t.wait("the next frame", |t| t.view(Viewer::frame) == Some((frame + 1) % 3));
}

#[test]
fn drawings_are_texts_with_a_preview() {
    let mut t = Test::new("drawing");
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><path d="M0 0h200v100H0z" fill="red"/></svg>"#;
    std::fs::write(t.folder.join("icon.svg"), drawing).unwrap();
    t.open("icon.svg");
    assert!(t.view(|_| ()).is_none() && t.notices().is_empty(), "it opens as text");
    // The preview offers the extension, and shows up once that was added.
    t.keys("ctrl-shift-v");
    assert_eq!(t.notices(), ["icon.svg opens with the extension Image Viewer"]);
    t.click_button();
    t.wait("the preview", |t| t.view(|_| ()).is_some());
    t.wait_for_pages();
    assert_eq!(t.work(|w, _| w.titles()), ["a.txt", "icon.svg", "icon.svg (preview)"]);
    assert!(t.count(has(RED)) > 10_000);
    // It follows what is saved in the text.
    t.keys("ctrl-pageup");
    assert!(t.view(|_| ()).is_none());
    std::thread::sleep(std::time::Duration::from_millis(20));
    t.keys("ctrl-a");
    t.type_text(&drawing.replace("red", "blue"));
    t.keys("ctrl-s ctrl-pagedown");
    t.wait("the new drawing", |t| t.count(has(BLUE)) > 10_000);
    // Other texts have none.
    t.keys("ctrl-pagedown ctrl-shift-v");
    assert_eq!(t.notices(), ["No extension has a preview for a.txt"]);
}
