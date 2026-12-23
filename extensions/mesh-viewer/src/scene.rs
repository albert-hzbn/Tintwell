//! Puts together what is drawn: the surface or a cut, its colors, and how the points are moved.

use space::{Ball, Color, Line, Mat3, Paint, Palette, Quat, Scene, Stick, Vec3, vec3};

use crate::{
    data::Result,
    mesh::{Field, Mesh, Model, Points},
    skin::{Cut, Skin, cut, smooth},
};

/// Which number of a field gives the color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Only,
    Length,
    /// The stress that counts for whether a metal starts to flow.
    Mises,
    One(usize),
}

/// A field by its name, since each step has it at another place.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub name: String,
    pub is_cells: bool,
    pub width: usize,
    pub part: Part,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Surface,
    Edges,
    Wires,
    /// Across x, y or z.
    Slice(usize),
    Contour,
    Arrows,
}

#[derive(Clone, Debug)]
pub struct Wish {
    pub color: Option<Shown>,
    pub style: Style,
    pub palette: usize,
    /// A field on points that says how far each has moved.
    pub moved_by: Option<String>,
    /// From 0 to 1.
    pub slider: f32,
    /// The lowest and highest number for the colors, if not those of this step.
    pub range: Option<(f32, f32)>,
}

pub struct Drawn {
    pub scene: Scene,
    pub range: Option<(f32, f32)>,
    /// What the slider does, and where it is.
    pub slider: Option<String>,
    pub note: Option<String>,
}

/// More would only fill the picture.
const MOST_ARROWS: usize = 2500;
const MOST_DOTS: usize = 1_500_000;
const DARK: Color = [38, 42, 50];
const PLAIN: Color = [150, 156, 168];

impl Shown {
    pub fn label(&self) -> String {
        const TWICE: [&str; 9] = ["XX", "XY", "XZ", "YX", "YY", "YZ", "ZX", "ZY", "ZZ"];
        const SIX: [&str; 6] = ["XX", "YY", "ZZ", "XY", "YZ", "XZ"];
        let name = if self.name.is_empty() { "?" } else { &self.name };
        match (self.part, self.width) {
            (Part::Only, _) => name.to_owned(),
            (Part::Length, _) => format!("{name}, length"),
            (Part::Mises, _) => format!("{name}, von Mises"),
            (Part::One(i), 2 | 3) => format!("{name} {}", ["X", "Y", "Z"][i]),
            (Part::One(i), 6) => format!("{name} {}", SIX[i]),
            (Part::One(i), 9) => format!("{name} {}", TWICE[i]),
            (Part::One(i), _) => format!("{name} {}", i + 1),
        }
    }

    fn of(&self, numbers: &[f32]) -> f32 {
        match (self.part, numbers) {
            (Part::Only, all) => all[0],
            (Part::One(i), all) => all[i],
            (Part::Length, all) => all.iter().map(|v| v * v).sum::<f32>().sqrt(),
            (Part::Mises, &[xx, yy, zz, xy, yz, xz] | &[xx, xy, xz, _, yy, yz, _, _, zz]) => {
                let pull = (xx - yy).powi(2) + (yy - zz).powi(2) + (zz - xx).powi(2);
                (pull / 2. + 3. * (xy * xy + yz * yz + xz * xz)).sqrt()
            }
            (Part::Mises, _) => f32::NAN,
        }
    }

    fn find<'a>(&self, mesh: &'a Mesh) -> Option<&'a Field> {
        let same = |f: &&Field| f.name == self.name && f.is_cells == self.is_cells && f.width == self.width;
        mesh.fields.iter().find(same)
    }

    fn values(&self, mesh: &Mesh) -> Result<Option<Vec<f32>>> {
        let Some(field) = self.find(mesh) else { return Ok(None) };
        let all = field.array.floats()?;
        Ok(Some(match self.width {
            1 => all,
            width => all.chunks_exact(width).map(|numbers| self.of(numbers)).collect(),
        }))
    }
}

/// Everything that can give a color.
pub fn colors(model: &Model) -> Vec<Shown> {
    const MOST: usize = 80;
    let mut all: Vec<Shown> = vec![];
    for field in model.parts.iter().flat_map(|mesh| &mesh.fields) {
        let shown =
            |part| Shown { name: field.name.clone(), is_cells: field.is_cells, width: field.width, part };
        if all.contains(&shown(Part::Only)) || all.contains(&shown(Part::One(0))) {
            continue;
        }
        let first = match field.width {
            1 => Part::Only,
            2 | 3 => Part::Length,
            6 | 9 => Part::Mises,
            _ => Part::One(0),
        };
        all.push(shown(first));
        let start = if first == Part::One(0) { 1 } else { 0 };
        if field.width > 1 {
            all.extend((start..field.width.min(9)).map(|i| shown(Part::One(i))));
        }
    }
    // Those on points can do more.
    all.sort_by_key(|color| color.is_cells);
    all.truncate(MOST);
    all
}

/// Fields that can move the points, and those that can be drawn as arrows.
pub fn directions(model: &Model) -> Vec<&Field> {
    let mut all: Vec<&Field> = vec![];
    for field in model.parts.iter().flat_map(|mesh| &mesh.fields).filter(|field| field.width == 3) {
        if !all.iter().any(|other| other.name == field.name && other.is_cells == field.is_cells) {
            all.push(field);
        }
    }
    all
}

fn range_of(values: &[f32], range: &mut (f32, f32)) {
    for value in values.iter().filter(|value| value.is_finite()) {
        *range = (range.0.min(*value), range.1.max(*value));
    }
}

/// The lowest and highest number of a field.
pub fn range(model: &Model, color: &Shown) -> Result<Option<(f32, f32)>> {
    let mut range = (f32::INFINITY, f32::NEG_INFINITY);
    for mesh in &model.parts {
        range_of(&color.values(mesh)?.unwrap_or_default(), &mut range);
    }
    Ok(Some(range).filter(|(low, high)| low <= high))
}

/// The corners of the box around everything.
pub fn bounds(model: &Model) -> (Vec3, Vec3) {
    let mut all = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let mut add = |place: Vec3| {
        if place.is_finite() {
            all = (all.0.min(place), all.1.max(place));
        }
    };
    for mesh in &model.parts {
        match &mesh.points {
            Points::List(places) => places.iter().for_each(|place| add(*place)),
            Points::Axes(axes) => {
                for end in [f32::min as fn(f32, f32) -> f32, f32::max] {
                    add(Vec3::from_array(std::array::from_fn(|i| {
                        axes[i].iter().copied().reduce(end).unwrap_or(0.)
                    })));
                }
            }
        }
    }
    if all.0.x > all.1.x { (Vec3::ZERO, Vec3::ZERO) } else { all }
}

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

fn outline(low: Vec3, high: Vec3, lines: &mut Vec<Line>) {
    let corner = |i: usize| {
        let pick = |bit: usize, low: f32, high: f32| if i >> bit & 1 == 1 { high } else { low };
        vec3(pick(0, low.x, high.x), pick(1, low.y, high.y), pick(2, low.z, high.z))
    };
    for from in 0..8usize {
        for bit in (0..3).filter(|bit| from >> bit & 1 == 0) {
            lines.push(Line { from: corner(from), to: corner(from | 1 << bit), color: PLAIN, width: 1. });
        }
    }
}

struct Painter {
    palette: Palette,
    range: Option<(f32, f32)>,
}

impl Painter {
    /// The place on the palette.
    fn part(&self, value: f32) -> f32 {
        match self.range {
            Some((low, high)) if high > low => (value - low) / (high - low),
            _ => value * 0. + 0.5,
        }
    }

    fn color(&self, value: Option<f32>) -> Color {
        match value.map(|value| self.part(value)) {
            Some(part) if part.is_finite() => self.palette[(part.clamp(0., 1.) * 255.) as usize],
            _ => PLAIN,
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

pub fn draw(model: &Model, skins: &[Skin], wish: &Wish) -> Result<Drawn> {
    let (low, high) = bounds(model);
    let size = high - low;
    let reach = (size.length() / 2.).max(f32::MIN_POSITIVE);
    let mut scene =
        Scene { turn: first_turn(size), palette: space::palette(wish.palette), ..Default::default() };
    let mut values = vec![];
    let mut own = (f32::INFINITY, f32::NEG_INFINITY);
    for mesh in &model.parts {
        let part = wish.color.as_ref().map(|color| color.values(mesh)).transpose()?.flatten();
        range_of(part.as_deref().unwrap_or_default(), &mut own);
        values.push(part);
    }
    let own = Some(own).filter(|(low, high)| low <= high);
    // Never “-0”.
    let range = wish.range.or(own).map(|(low, high)| (low + 0., high + 0.));
    let painter = Painter { palette: scene.palette, range };
    let (mut slider, mut note) = (None, None);

    // How far the points are moved.
    let mut moves: Vec<Option<Vec<f32>>> = vec![None; model.parts.len()];
    let mut times = 0.;
    if let Some(name) = &wish.moved_by {
        for (mesh, moves) in model.parts.iter().zip(&mut moves) {
            let field = mesh.fields.iter().find(|f| f.name == *name && !f.is_cells && f.width == 3);
            *moves = field.map(|field| field.array.floats()).transpose()?;
        }
        let lengths = moves.iter().flatten().flat_map(|all| all.as_chunks::<3>().0);
        let far = lengths.map(|v| Vec3::from_slice(v).length()).filter(|v| v.is_finite()).fold(0., f32::max);
        // The middle of the slider is easy to see, or how it really is.
        let middle = if far > 0. { (0.2 * reach / far).max(1.) } else { 1. };
        times = match matches!(wish.style, Style::Slice(_) | Style::Contour) {
            true => middle,
            false => 2. * middle * wish.slider.clamp(0., 1.),
        };
        if (times - 1.).abs() < 0.05 {
            times = 1.;
        }
        let text = match times {
            1. => "Moved as far as it is".to_owned(),
            _ => format!("Moved {} times as far", short(times)),
        };
        slider = Some(text);
    }

    let mut everything: Vec<Vec3> = vec![];
    let mut paints: Vec<f32> = vec![];
    let is_cells = wish.color.as_ref().is_some_and(|color| color.is_cells);
    let has_color = values.iter().any(Option::is_some);
    for (index, mesh) in model.parts.iter().enumerate() {
        let skin = &skins[index];
        let values = values[index].as_deref();
        let moves = moves[index].as_deref();
        let at = |point: u32| {
            let place = mesh.points.at(point as usize);
            match moves.and_then(|moves| moves.get(point as usize * 3..point as usize * 3 + 3)) {
                Some(more) => place + Vec3::from_slice(more) * times,
                None => place,
            }
        };
        let on_cell = |cell: u32| values.filter(|_| is_cells).and_then(|v| v.get(cell as usize)).copied();
        let on_point = |point: u32| values.filter(|_| !is_cells).and_then(|v| v.get(point as usize)).copied();
        let color_of = |point: u32, cell: u32| painter.color(on_point(point).or(on_cell(cell)));

        // Triangles between places, with what gives their colors.
        let mut places: Vec<Vec3> = vec![];
        let mut on_places: Vec<f32> = vec![];
        let mut triangles: Vec<[u32; 3]> = vec![];
        let mut cells: Vec<u32> = vec![];
        let add_skin = |places: &mut Vec<Vec3>,
                        on_places: &mut Vec<f32>,
                        triangles: &mut Vec<[u32; 3]>,
                        cells: &mut Vec<u32>| {
            let mut new = std::collections::HashMap::new();
            let mut table: Vec<u32> = vec![];
            // A table is faster, unless it would be nearly empty.
            let is_dense = skin.points.len() * 8 > mesh.points.count();
            if is_dense {
                table = vec![u32::MAX; mesh.points.count()];
            }
            let mut place = |point: u32| {
                let next = places.len() as u32;
                let found =
                    if is_dense { &mut table[point as usize] } else { new.entry(point).or_insert(u32::MAX) };
                if *found == u32::MAX {
                    *found = next;
                    places.push(at(point));
                    on_places.push(on_point(point).map_or(f32::NAN, |v| painter.part(v)));
                }
                *found
            };
            for (points, cell) in skin.faces() {
                let first = place(points[0]);
                let mut before = place(points[1]);
                for point in &points[2..] {
                    let next = place(*point);
                    triangles.push([first, before, next]);
                    cells.push(cell);
                    before = next;
                }
            }
        };
        let mut add_cut = |cut: Cut, scene: &mut Scene, color: Option<Color>| {
            let mix = |(a, b, part): (u32, u32, f32)| Some(on_point(a)? * (1. - part) + on_point(b)? * part);
            let place = |(a, b, part): (u32, u32, f32)| at(a).lerp(at(b), part);
            for [from, to] in &cut.lines {
                let (from, to) = (cut.places[*from as usize], cut.places[*to as usize]);
                let color = color.unwrap_or_else(|| painter.color(mix(from)));
                scene.lines.push(Line { from: place(from), to: place(to), color, width: 1.8 });
            }
            places = cut.places.iter().map(|p| place(*p)).collect();
            on_places = cut.places.iter().map(|p| mix(*p).map_or(f32::NAN, |v| painter.part(v))).collect();
            triangles = cut.triangles;
            cells = cut.triangle_cells;
        };
        match wish.style {
            Style::Slice(axis) => {
                let part = wish.slider.clamp(0., 1.);
                let (low, high) = (low[axis], high[axis]);
                // At the very ends there would be nothing.
                let inside = (high - low) * 1e-4;
                let level =
                    (low + (high - low) * part).clamp(low + inside, (high - inside).max(low + inside));
                let real = level as f64 + model.origin.map_or(0., |origin| origin[axis]);
                slider = Some(format!("{} = {}", ["x", "y", "z"][axis], short(real as f32)));
                let value = |point: u32| mesh.points.at(point as usize)[axis];
                add_cut(cut(mesh, &value, level), &mut scene, None);
            }
            Style::Contour => match (values, painter.range) {
                (Some(numbers), Some((low, high))) if !is_cells => {
                    let inside = (high - low) * 1e-4;
                    let level = low + (high - low) * wish.slider.clamp(0., 1.);
                    let level = level.clamp(low + inside, (high - inside).max(low + inside));
                    let name = wish.color.as_ref().map(Shown::label).unwrap_or_default();
                    slider = Some(format!("{name} = {}", short(level)));
                    let is_solid = skin.is_flat() || size.min_element() > size.max_element() * 1e-5;
                    let found = cut(mesh, &|point| numbers[point as usize], level);
                    let line = if is_solid { None } else { Some(DARK) };
                    if found.triangles.is_empty() && !skin.is_flat() && !is_solid {
                        // In a flat mesh they are lines on it.
                        add_cut(Cut { triangles: vec![], ..found }, &mut scene, line);
                        (places, on_places, triangles, cells) = (vec![], vec![], vec![], vec![]);
                        add_skin(&mut places, &mut on_places, &mut triangles, &mut cells);
                    } else {
                        add_cut(found, &mut scene, line);
                    }
                }
                _ => {
                    note = Some("Contours need a color by numbers on points".to_owned());
                    add_skin(&mut places, &mut on_places, &mut triangles, &mut cells);
                }
            },
            Style::Arrows => {
                let same = |f: &&Field| {
                    f.width == 3
                        && wish.color.as_ref().is_some_and(|c| c.name == f.name && c.is_cells == f.is_cells)
                };
                let field =
                    mesh.fields.iter().find(same).or_else(|| mesh.fields.iter().find(|f| f.width == 3));
                if let Some(field) = field {
                    let numbers = field.array.floats()?;
                    let count = numbers.len() / 3;
                    let longest = numbers.as_chunks::<3>().0.iter().map(|v| Vec3::from_slice(v).length());
                    let longest = longest.filter(|v| v.is_finite()).fold(0., f32::max);
                    let shown = count.min(MOST_ARROWS / model.parts.len().max(1)).max(1);
                    let (every, room) = (count.div_ceil(shown).max(1), reach * 2. / (shown as f32).cbrt());
                    // Not a divisor of the rows, or whole planes would be without any.
                    let every = if every > 2 && every % 2 == 0 { every + 1 } else { every };
                    let middles = if field.is_cells { middles(mesh) } else { vec![] };
                    for i in (0..count).step_by(every) {
                        let arrow = Vec3::from_slice(&numbers[i * 3..i * 3 + 3]);
                        let part = arrow.length() / longest.max(f32::MIN_POSITIVE);
                        if part.is_nan() || part < 0.01 {
                            continue;
                        }
                        let from = if field.is_cells { middles[i] } else { at(i as u32) };
                        let to = from + arrow.normalize_or_zero() * room * part.max(0.15);
                        let color = color_of(i as u32, i as u32);
                        let colors = [color; 2];
                        let neck = from.lerp(to, 0.65);
                        let thick = room * 0.035;
                        scene.sticks.push(Stick { from, to: neck, radius: thick, colors });
                        scene.sticks.push(Stick {
                            from: neck,
                            to: from.lerp(to, 0.85),
                            radius: thick * 2.4,
                            colors,
                        });
                        scene.sticks.push(Stick { from: neck, to, radius: thick * 1.3, colors });
                    }
                }
            }
            Style::Surface | Style::Edges => {
                add_skin(&mut places, &mut on_places, &mut triangles, &mut cells);
            }
            Style::Wires => {}
        }
        if matches!(wish.style, Style::Edges | Style::Wires) {
            for ([from, to], cell) in skin.edges() {
                let color = if wish.style == Style::Edges { DARK } else { color_of(from, cell) };
                scene.lines.push(Line { from: at(from), to: at(to), color, width: 0.7 });
            }
        }
        if matches!(wish.style, Style::Surface | Style::Edges | Style::Wires | Style::Contour) {
            let width = if skin.is_flat() { 2. } else { 1. };
            for ([from, to], cell) in &skin.lines {
                scene.lines.push(Line { from: at(*from), to: at(*to), color: color_of(*from, *cell), width });
            }
            let step = skin.dots.len().div_ceil(MOST_DOTS).max(1);
            if step > 1 {
                note = Some(format!("Every {step}th point is drawn"));
            }
            let sides = size.to_array().map(|side| side.max(reach * 0.02));
            let room = (sides.iter().product::<f32>() / skin.dots.len().max(1) as f32).cbrt();
            let radius = if skin.is_flat() { (room * 0.35).min(reach * 0.05) } else { reach * 0.004 };
            for (point, cell) in skin.dots.iter().step_by(step) {
                scene.balls.push(Ball { at: at(*point), radius, color: color_of(*point, *cell) });
            }
        }
        if skin.unknown > 0 {
            note = Some(format!("{} cells have a shape that is not supported", skin.unknown));
        }

        let mut copies: Vec<u32> = vec![];
        let normals = smooth(&mut places, &mut triangles, |from| copies.push(from));
        copies.into_iter().for_each(|from| on_places.push(on_places[from as usize]));
        let base = scene.surface.points.len() as u32;
        everything.extend(&places);
        scene.surface.points.append(&mut places);
        scene.surface.normals.extend(normals);
        scene.surface.triangles.extend(triangles.iter().map(|three| three.map(|i| i + base)));
        match is_cells {
            true => paints.extend(cells.iter().map(|c| on_cell(*c).map_or(f32::NAN, |v| painter.part(v)))),
            false => paints.extend(on_places),
        }
    }
    scene.surface.paint = match has_color {
        true if is_cells => Paint::Triangles(paints),
        true => Paint::Points(paints),
        false => Paint::Plain,
    };
    if matches!(wish.style, Style::Slice(_) | Style::Contour | Style::Arrows) && size.min_element() > 0. {
        outline(low, high, &mut scene.lines);
    }
    // The view stays when something else is drawn, unless the points have moved.
    let corners = (0..8usize).map(|i| {
        let pick = |bit: usize, low: f32, high: f32| if i >> bit & 1 == 1 { high } else { low };
        vec3(pick(0, low.x, high.x), pick(1, low.y, high.y), pick(2, low.z, high.z))
    });
    let corners: Vec<Vec3> = corners.collect();
    scene.fit(corners.into_iter(), 0.);
    if times != 0. {
        let far = everything.iter().map(|p| p.distance(scene.center)).filter(|far| far.is_finite());
        scene.reach = far.fold(scene.reach, f32::max).min(scene.reach * 4.);
    }
    Ok(Drawn { scene, range: painter.range.filter(|_| has_color), slider, note })
}

/// The middle of each cell.
fn middles(mesh: &Mesh) -> Vec<Vec3> {
    let mut all = vec![Vec3::ZERO; mesh.cell_count()];
    crate::skin::each_middle(mesh, |cell, middle| all[cell] = middle);
    all
}
