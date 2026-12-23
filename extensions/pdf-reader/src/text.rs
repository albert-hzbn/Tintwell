//! The text of a page. PDF files only say where each glyph goes, so spaces and line breaks have to be
//! found from the gaps between them.

use extension::Text;
use hayro::{
    hayro_interpret::{
        BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
        InterpreterSettings, SoftMask,
        font::{Glyph, GlyphRun},
        hayro_cmap::BfString,
        interpret_page,
        util::TransformExt,
    },
    hayro_syntax::page::Page,
    kurbo::{BezPath, Point, Rect},
};

/// Letters that are drawn as one, as people type them when they look for a word.
const LIGATURES: [(char, &str); 5] = [('ﬀ', "ff"), ('ﬁ', "fi"), ('ﬂ', "fl"), ('ﬃ', "ffi"), ('ﬄ', "ffl")];

pub fn of<'a>(page: &'a Page<'a>, settings: &InterpreterSettings) -> Text {
    let (width, height) = page.render_dimensions();
    let area = Rect::new(0., 0., width as f64, height as f64);
    let cache = InterpreterCache::new();
    let transform = page.initial_transform(true).to_kurbo();
    let mut context = Context::new(transform, area, &cache, page.xref(), settings.clone());
    let mut found = Found { text: Text::default(), last: None, run: None, area };
    interpret_page(page, &mut context, &mut found);
    found.text
}

struct Found {
    text: Text,
    last: Option<Last>,
    /// Where the last run started. Text with an outline is drawn twice.
    run: Option<(Point, usize)>,
    area: Rect,
}

struct Last {
    /// Where the next glyph would be if there was no gap.
    end: Point,
    size: f64,
    is_space: bool,
}

impl Found {
    fn add(&mut self, text: &str, start: Point, end: Point, size: f64, place: Rect) {
        let is_space = text.chars().all(char::is_whitespace);
        if let Some(last) = &self.last {
            let size = size.max(last.size);
            // Along the direction of writing, and across it.
            let direction = (end - start) / (end - start).hypot().max(1e-6);
            let gap = start - last.end;
            let (along, across) = (gap.dot(direction), gap.cross(direction).abs());
            if across > size * 0.5 || along < -size * 2. {
                self.text.push("\n", [0.; 4]);
            } else if along > size * 0.18 && !last.is_space && !is_space {
                self.text.push(" ", [0.; 4]);
            }
        }
        self.last = Some(Last { end, size, is_space });
        let edges = [place.x0, place.y0, place.x1, place.y1].map(|edge| edge as f32);
        self.text.push(if is_space { " " } else { text }, edges);
    }
}

impl<'a> Device<'a> for Found {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let glyphs = run.glyphs();
        let Some(first) = glyphs.first() else { return };
        let begin = (props.transform * first.transform() * Point::ZERO, glyphs.len());
        if self.run.replace(begin) == Some(begin) {
            return;
        }
        for glyph in glyphs {
            let text = match glyph.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(text)) => text,
                None => continue,
            };
            let advance = match &**glyph {
                Glyph::Outline(glyph) => glyph.advance_width(),
                Glyph::Type3(glyph) => glyph.advance_width(),
            };
            // Glyphs are 1000 units high.
            let width = advance.filter(|w| *w > 0.).unwrap_or(500.) as f64;
            let transform = props.transform * glyph.transform();
            let (start, end) = (transform * Point::ZERO, transform * Point::new(width, 0.));
            let size = (transform * Point::new(0., 1000.) - start).hypot();
            let place = transform.transform_rect_bbox(Rect::new(0., -220., width, 780.));
            let finite = place.is_finite() && size.is_finite();
            let mut text: String = text.chars().filter(|c| !c.is_control()).collect();
            for (ligature, letters) in LIGATURES {
                if text.contains(ligature) {
                    text = text.replace(ligature, letters);
                }
            }
            if finite && !text.is_empty() && place.overlaps(self.area) {
                self.add(&text, start, end, size, place.intersect(self.area));
            }
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
