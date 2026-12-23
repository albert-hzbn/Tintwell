//! Puts together what is drawn: the surface or a cut, its colors, and how the points are moved.

use space::{Ball, Color, Line, Mat3, Paint, Quat, Scene, Stick, Vec3, vec3};

use super::{
    Drawn, Shown, Style, Wish, bounds, range_of,
    shape::{PLAIN, Painter, Part, Shape},
};
use crate::{
    data::Result,
    mesh::{Field, Mesh, Model},
    skin::{Cut, Skin, cut, each_middle},
};

/// More would only fill the picture.
const MOST_ARROWS: usize = 2500;
const MOST_DOTS: usize = 1_500_000;
const DARK: Color = [38, 42, 50];

/// Flat things are seen from the front.
fn first_turn(size: Vec3) -> Quat {
    let thin = size.max_element() * 1e-5;
    // Which axes point right, up and at the user.
    let look =
        |right: Vec3, up: Vec3| Quat::from_mat3(&Mat3::from_cols(right, up, right.cross(up)).transpose());
    if size.z <= thin {
        Quat::IDENTITY
    } else if size.y <= thin {
        look(Vec3::X, Vec3::Z)
    } else if size.x <= thin {
        look(Vec3::Y, Vec3::Z)
    } else {
        Scene::from_above()
    }
}

/// The corners of a box. The bits of the number say which.
fn corner(low: Vec3, high: Vec3, number: usize) -> Vec3 {
    let pick = |bit: usize| if number >> bit & 1 == 1 { high[bit] } else { low[bit] };
    vec3(pick(0), pick(1), pick(2))
}

fn outline(low: Vec3, high: Vec3, lines: &mut Vec<Line>) {
    for from in 0..8usize {
        for bit in (0..3).filter(|bit| from >> bit & 1 == 0) {
            let (from, to) = (corner(low, high, from), corner(low, high, from | 1 << bit));
            lines.push(Line { from, to, color: PLAIN, width: 1. });
        }
    }
}

fn short(value: f32) -> String {
    match value.abs() {
        0. => "0".into(),
        size if !(1e-3..1e5).contains(&size) => format!("{value:.2e}"),
        size if size >= 100. => format!("{value:.0}"),
        _ => format!("{value:.3}").trim_end_matches('0').trim_end_matches('.').to_owned(),
    }
}

/// The middle of each cell.
fn middles(mesh: &Mesh) -> Vec<Vec3> {
    let mut all = vec![Vec3::ZERO; mesh.cell_count()];
    each_middle(mesh, |cell, middle| all[cell] = middle);
    all
}

/// The slider between two ends, but not at them, since there would be nothing.
fn between(low: f32, high: f32, slider: f32) -> f32 {
    let inside = (high - low) * 1e-4;
    (low + (high - low) * slider.clamp(0., 1.)).clamp(low + inside, (high - inside).max(low + inside))
}

/// How far the points of each part are moved, and how many times as far as they are.
struct Moves {
    parts: Vec<Option<Vec<f32>>>,
    times: f32,
}

impl Moves {
    fn new(model: &Model, wish: &Wish, reach: f32) -> Result<Moves> {
        let Some(name) = &wish.moved_by else {
            return Ok(Moves { parts: vec![None; model.parts.len()], times: 0. });
        };
        let field = |mesh: &Mesh| {
            let field = mesh.fields.iter().find(|f| f.name == *name && !f.is_cells && f.width == 3);
            field.map(|field| field.array.floats()).transpose()
        };
        let parts = model.parts.iter().map(field).collect::<Result<Vec<_>>>()?;
        let lengths = parts.iter().flatten().flat_map(|all| all.as_chunks::<3>().0);
        let far = lengths.map(|v| Vec3::from_slice(v).length()).filter(|v| v.is_finite()).fold(0., f32::max);
        // The middle of the slider is easy to see, or how it really is.
        let middle = if far > 0. { (0.2 * reach / far).max(1.) } else { 1. };
        let mut times = match matches!(wish.style, Style::Slice(_) | Style::Contour) {
            true => middle,
            false => 2. * middle * wish.slider.clamp(0., 1.),
        };
        if (times - 1.).abs() < 0.05 {
            times = 1.;
        }
        Ok(Moves { parts, times })
    }

    fn about(&self) -> String {
        match self.times {
            1. => "Moved as far as it is".to_owned(),
            times => format!("Moved {} times as far", short(times)),
        }
    }
}

/// A picture while it is made, part by part.
struct Drawing<'a> {
    model: &'a Model,
    wish: &'a Wish,
    low: Vec3,
    high: Vec3,
    /// Half of the way through everything.
    reach: f32,
    scene: Scene,
    slider: Option<String>,
    note: Option<String>,
    /// For the points or triangles of the surface.
    paints: Vec<f32>,
}

impl Drawing<'_> {
    fn size(&self) -> Vec3 {
        self.high - self.low
    }

    /// Whether everything is in one plane.
    fn is_thin(&self) -> bool {
        self.size().min_element() <= self.size().max_element() * 1e-5
    }

    fn add(&mut self, part: &Part) -> Result<()> {
        let shape = match self.wish.style {
            Style::Slice(axis) => self.slice(part, axis),
            Style::Contour => self.contour(part),
            Style::Arrows => {
                self.arrows(part)?;
                Shape::default()
            }
            Style::Surface | Style::Edges => Shape::skin(part),
            Style::Wires => Shape::default(),
        };
        if matches!(self.wish.style, Style::Edges | Style::Wires) {
            self.edges(part);
        }
        if !matches!(self.wish.style, Style::Slice(_) | Style::Arrows) {
            self.lines_and_dots(part);
        }
        if part.skin.unknown > 0 {
            self.note = Some(format!("{} cells have a shape that is not supported", part.skin.unknown));
        }
        self.paints.extend(shape.join(part, &mut self.scene.surface));
        Ok(())
    }

    fn slice(&mut self, part: &Part, axis: usize) -> Shape {
        let level = between(self.low[axis], self.high[axis], self.wish.slider);
        let real = level as f64 + self.model.origin.map_or(0., |origin| origin[axis]);
        self.slider = Some(format!("{} = {}", ["x", "y", "z"][axis], short(real as f32)));
        let value = |point: u32| part.mesh.points.at(point as usize)[axis];
        Shape::cut(part, cut(part.mesh, &value, level), None, &mut self.scene.lines)
    }

    fn contour(&mut self, part: &Part) -> Shape {
        let (Some(numbers), Some((low, high)), false) = (part.values, part.painter.range, part.is_cells)
        else {
            self.note = Some("Contours need a color by numbers on points".to_owned());
            return Shape::skin(part);
        };
        let level = between(low, high, self.wish.slider);
        let name = self.wish.color.as_ref().map(Shown::label).unwrap_or_default();
        self.slider = Some(format!("{name} = {}", short(level)));
        let is_flat = part.skin.is_flat();
        let found = cut(part.mesh, &|point| numbers[point as usize], level);
        let color = if is_flat || !self.is_thin() { None } else { Some(DARK) };
        if found.triangles.is_empty() && color.is_some() {
            // In a flat mesh they are lines on it.
            Shape::cut(part, Cut { triangles: vec![], ..found }, color, &mut self.scene.lines);
            return Shape::skin(part);
        }
        Shape::cut(part, found, color, &mut self.scene.lines)
    }

    /// Arrows for the field that gives the color, or else for the first with directions.
    fn arrows(&mut self, part: &Part) -> Result<()> {
        let mesh = part.mesh;
        let color = self.wish.color.as_ref();
        let same = |f: &&Field| color.is_some_and(|c| c.name == f.name && c.is_cells == f.is_cells);
        let all = || mesh.fields.iter().filter(|field| field.width == 3);
        let Some(field) = all().find(same).or_else(|| all().next()) else { return Ok(()) };
        let numbers = field.array.floats()?;
        let count = numbers.len() / 3;
        let longest = numbers.as_chunks::<3>().0.iter().map(|v| Vec3::from_slice(v).length());
        let longest = longest.filter(|v| v.is_finite()).fold(0., f32::max);
        let shown = count.min(MOST_ARROWS / self.model.parts.len().max(1)).max(1);
        let (every, room) = (count.div_ceil(shown).max(1), self.reach * 2. / (shown as f32).cbrt());
        // Not a divisor of the rows, or whole planes would be without any.
        let every = if every > 2 && every % 2 == 0 { every + 1 } else { every };
        let middles = if field.is_cells { middles(mesh) } else { vec![] };
        for i in (0..count).step_by(every) {
            let arrow = Vec3::from_slice(&numbers[i * 3..i * 3 + 3]);
            let length = arrow.length() / longest.max(f32::MIN_POSITIVE);
            if length.is_nan() || length < 0.01 {
                continue;
            }
            let from = if field.is_cells { middles[i] } else { part.at(i as u32) };
            let to = from + arrow.normalize_or_zero() * room * length.max(0.15);
            let color = part.color(i as u32, i as u32);
            let colors = [color; 2];
            let neck = from.lerp(to, 0.65);
            let thick = room * 0.035;
            self.scene.sticks.push(Stick { from, to: neck, radius: thick, colors });
            self.scene.sticks.push(Stick {
                from: neck,
                to: from.lerp(to, 0.85),
                radius: thick * 2.4,
                colors,
            });
            self.scene.sticks.push(Stick { from: neck, to, radius: thick * 1.3, colors });
        }
        Ok(())
    }

    fn edges(&mut self, part: &Part) {
        for ([from, to], cell) in part.skin.edges() {
            let color = if self.wish.style == Style::Edges { DARK } else { part.color(from, cell) };
            self.scene.lines.push(Line { from: part.at(from), to: part.at(to), color, width: 0.7 });
        }
    }

    /// Cells that are only lines or points.
    fn lines_and_dots(&mut self, part: &Part) {
        let skin = part.skin;
        let width = if skin.is_flat() { 2. } else { 1. };
        for ([from, to], cell) in &skin.lines {
            let color = part.color(*from, *cell);
            self.scene.lines.push(Line { from: part.at(*from), to: part.at(*to), color, width });
        }
        let step = skin.dots.len().div_ceil(MOST_DOTS).max(1);
        if step > 1 {
            self.note = Some(format!("Every {step}th point is drawn"));
        }
        let sides = self.size().to_array().map(|side| side.max(self.reach * 0.02));
        let room = (sides.iter().product::<f32>() / skin.dots.len().max(1) as f32).cbrt();
        let radius = if skin.is_flat() { (room * 0.35).min(self.reach * 0.05) } else { self.reach * 0.004 };
        for (point, cell) in skin.dots.iter().step_by(step) {
            self.scene.balls.push(Ball { at: part.at(*point), radius, color: part.color(*point, *cell) });
        }
    }

    /// Looks at all of it. The view stays when something else is drawn, unless the points have moved.
    fn fit(&mut self, has_moved: bool) {
        let (low, high) = (self.low, self.high);
        self.scene.fit((0..8).map(|number| corner(low, high, number)), 0.);
        if has_moved {
            let scene = &mut self.scene;
            let far = scene.surface.points.iter().map(|p| p.distance(scene.center));
            let far = far.filter(|far| far.is_finite()).fold(scene.reach, f32::max);
            scene.reach = far.min(scene.reach * 4.);
        }
    }
}

/// The numbers of the color for each part, and the lowest and highest of them.
type Values = (Vec<Option<Vec<f32>>>, Option<(f32, f32)>);

fn values(model: &Model, color: Option<&Shown>) -> Result<Values> {
    let mut range = (f32::INFINITY, f32::NEG_INFINITY);
    let mut all = vec![];
    for mesh in &model.parts {
        let part = color.map(|color| color.values(mesh)).transpose()?.flatten();
        range_of(part.as_deref().unwrap_or_default(), &mut range);
        all.push(part);
    }
    Ok((all, Some(range).filter(|(low, high)| low <= high)))
}

pub fn draw(model: &Model, skins: &[Skin], wish: &Wish) -> Result<Drawn> {
    let (low, high) = bounds(model);
    let size = high - low;
    let reach = (size.length() / 2.).max(f32::MIN_POSITIVE);
    let (values, own) = values(model, wish.color.as_ref())?;
    // Never “-0”.
    let range = wish.range.or(own).map(|(low, high)| (low + 0., high + 0.));
    let palette = space::palette(wish.palette);
    let painter = Painter { palette, range };
    let moves = Moves::new(model, wish, reach)?;
    let is_cells = wish.color.as_ref().is_some_and(|color| color.is_cells);

    let scene = Scene { turn: first_turn(size), palette, ..Default::default() };
    let slider = wish.moved_by.is_some().then(|| moves.about());
    let mut drawing = Drawing { model, wish, low, high, reach, scene, slider, note: None, paints: vec![] };
    for (index, mesh) in model.parts.iter().enumerate() {
        drawing.add(&Part {
            mesh,
            skin: &skins[index],
            painter: &painter,
            values: values[index].as_deref(),
            is_cells,
            moves: moves.parts[index].as_deref(),
            times: moves.times,
        })?;
    }

    let has_color = values.iter().any(Option::is_some);
    drawing.scene.surface.paint = match (has_color, is_cells) {
        (true, true) => Paint::Triangles(std::mem::take(&mut drawing.paints)),
        (true, false) => Paint::Points(std::mem::take(&mut drawing.paints)),
        (false, _) => Paint::Plain,
    };
    if matches!(wish.style, Style::Slice(_) | Style::Contour | Style::Arrows) && size.min_element() > 0. {
        outline(low, high, &mut drawing.scene.lines);
    }
    drawing.fit(moves.times != 0.);
    let Drawing { scene, slider, note, .. } = drawing;
    Ok(Drawn { scene, range: range.filter(|_| has_color), slider, note })
}
