//! How pictures and explanations look.

use extension::form::{Align, Drawing, Ink, Shape};
use gpui::{
    App, Bounds, FontWeight, IntoElement, PathBuilder, Pixels, Rgba, TextRun, Window, canvas, div, point,
    prelude::*, px, relative,
};

use super::FormView;
use crate::theme;

/// How wide a drawing is compared to its height, which are 100 and 56.
const SIZE: (f32, f32) = (100., 56.);
/// The size of the letters of what explains something else.
pub(super) const SMALL: f32 = 12.;

pub(crate) fn color(ink: Ink) -> Rgba {
    match ink {
        Ink::Text => theme::text(),
        Ink::Faint => theme::muted(),
        Ink::Accent => theme::accent(),
        Ink::Good => gpui::rgb(0x3fa564),
        Ink::Careful => gpui::rgb(0xd9952c),
        Ink::Bad => theme::danger(),
        Ink::Rgb([red, green, blue]) => gpui::rgb(u32::from_be_bytes([0, red, green, blue])),
    }
}

impl FormView {
    /// What the chosen field does. In a narrow window it is below the fields, with the picture beside the words.
    pub(super) fn render_details(&self, is_narrow: bool) -> impl IntoElement + use<> {
        let details = &self.form.details;
        let picture = details.pictures.get(self.picture).cloned().map(|drawing| {
            let (width, height) = SIZE;
            let frame = div().rounded_md().border_1().border_color(theme::border());
            let frame = frame.bg(theme::background()).aspect_ratio(width / height).child(picture(drawing));
            if is_narrow { frame.w(relative(0.36)).flex_none() } else { frame.w_full() }
        });
        let caption = (!details.caption.is_empty()).then(|| {
            let caption = div().text_size(theme::scaled(SMALL)).text_color(theme::muted());
            caption.when(!is_narrow, |d| d.text_center()).child(details.caption.clone())
        });
        // The problems are above the fields.
        let notes = self.form.notes.iter().filter(|note| !note.is_problem);
        let notes = notes.map(|note| div().text_color(theme::muted()).child(note.text.clone()));
        let title = div().text_size(theme::scaled(if is_narrow { 15. } else { 18. }));
        let title = title.font_weight(FontWeight::BOLD).child(details.title.clone());
        let words = details.paragraphs.iter().map(|text| div().child(text.clone()));
        let part = div().id("details").overflow_y_scroll();
        if is_narrow {
            let part = part.flex_1().min_w_0().h_full().flex().flex_col().gap_2();
            let part = part.child(title).children(words).children(notes).children(caption);
            let row = div().h(relative(0.34)).flex_none().p_3().flex().items_start().gap_3();
            row.border_t_1().border_color(theme::border()).children(picture).child(part).into_any_element()
        } else {
            let part = part.flex_1().min_w_0().h_full().p_4().flex().flex_col().gap_3();
            let part = part.border_l_1().border_color(theme::border()).child(title).children(picture);
            part.children(caption).children(words).children(notes).into_any_element()
        }
    }
}

/// A drawing that fills what it is in.
pub(super) fn picture(drawing: Drawing) -> impl IntoElement {
    canvas(|_, _, _| {}, move |bounds, _, window, cx| paint(&drawing, bounds, window, cx)).size_full()
}

fn paint(drawing: &Drawing, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let unit = (f32::from(bounds.size.width) / SIZE.0).min(f32::from(bounds.size.height) / SIZE.1);
    let left = (bounds.size.width - px(SIZE.0 * unit)) / 2.;
    let at = |[x, y]: [f32; 2]| bounds.origin + point(left + px(x * unit), px(y * unit));
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        for shape in &drawing.0 {
            match shape {
                Shape::Line { points, color: ink, width, dashed } if points.len() > 1 => {
                    let mut path = PathBuilder::stroke(px((width * unit).max(1.)));
                    if *dashed {
                        path = path.dash_array(&[px(1.5 * unit), px(1.2 * unit)]);
                    }
                    path.move_to(at(points[0]));
                    points[1..].iter().for_each(|p| path.line_to(at(*p)));
                    path.build().into_iter().for_each(|path| window.paint_path(path, color(*ink)));
                }
                Shape::Area { points, color: ink, opacity } if points.len() > 2 => {
                    let mut path = PathBuilder::fill();
                    path.move_to(at(points[0]));
                    points[1..].iter().for_each(|p| path.line_to(at(*p)));
                    path.close();
                    let color = Rgba { a: opacity.clamp(0., 1.), ..color(*ink) };
                    path.build().into_iter().for_each(|path| window.paint_path(path, color));
                }
                Shape::Dot { at: middle, radius, color: ink } => {
                    let radius = px((radius * unit).max(0.5));
                    let corner = at(*middle) - point(radius, radius);
                    let dot = Bounds::new(corner, gpui::size(radius * 2., radius * 2.));
                    window.paint_quad(gpui::fill(dot, color(*ink)).corner_radii(radius));
                }
                Shape::Words { at: place, text, color: ink, size, align } if !text.is_empty() => {
                    let run = TextRun {
                        len: text.len(),
                        font: window.text_style().font(),
                        color: color(*ink).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let size = px((size * unit).max(9.));
                    let line = window.text_system().shape_line(text.clone().into(), size, &[run], None);
                    let back = match align {
                        Align::Left => px(0.),
                        Align::Middle => line.width / 2.,
                        Align::Right => line.width,
                    };
                    let corner = at(*place) - point(back, size * 0.6);
                    let _ = line.paint(corner, size * 1.2, gpui::TextAlign::Left, None, window, cx);
                }
                _ => {}
            }
        }
    });
}
