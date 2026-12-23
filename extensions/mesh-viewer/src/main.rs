//! Shows what simulations write for VTK: finite elements, phase fields, flows and particles. It reads the
//! files by itself, so nothing else has to be installed.

mod cells;
mod data;
mod files;
mod legacy;
mod mesh;
mod scene;
mod skin;
mod xml;

use std::collections::VecDeque;

use extension::{Answer, Ask, Choice, Look, Scale, Seen, Session, Solid, Text, serve};
use files::{Folder, Step, Trouble};
use mesh::{Model, Points};
use scene::{Shown, Style, Wish};
use skin::Skin;

fn main() {
    serve(view);
}

/// Steps that were shown stay for a while, so that playing them again is fast.
const KEPT_POINTS: usize = 6_000_000;

struct Loaded {
    step: usize,
    model: Model,
    skins: Vec<Skin>,
}

impl Loaded {
    fn new(step: usize, model: Model) -> Loaded {
        let skins = model.parts.iter().map(Skin::new).collect();
        Loaded { step, model, skins }
    }

    fn size(&self) -> usize {
        self.model.parts.iter().map(|mesh| mesh.points.count() + mesh.cell_count()).sum()
    }
}

/// What the options of the choices mean.
struct Options {
    colors: Vec<Option<Shown>>,
    styles: Vec<Style>,
    moves: Vec<Option<String>>,
    has_moves: bool,
    has_steps: bool,
}

impl Options {
    fn new(model: &Model, steps: usize) -> (Options, Vec<Choice>) {
        let choice =
            |name: &str, options: Vec<String>, first: usize| Choice { name: name.into(), options, first };
        let colors: Vec<Option<Shown>> =
            std::iter::once(None).chain(scene::colors(model).into_iter().map(Some)).collect();
        let (low, high) = scene::bounds(model);
        let size = high - low;
        let is_solid = size.min_element() > size.max_element() * 1e-5;
        let mut styles =
            vec![(Style::Surface, "Surface"), (Style::Edges, "Surface with edges"), (Style::Wires, "Wires")];
        if is_solid {
            styles.extend([
                (Style::Slice(0), "Slice across X"),
                (Style::Slice(1), "Slice across Y"),
                (Style::Slice(2), "Slice across Z"),
            ]);
        }
        if colors.iter().flatten().any(|color| !color.is_cells) {
            styles.push((Style::Contour, "Contour"));
        }
        let directions = scene::directions(model);
        if !directions.is_empty() {
            styles.push((Style::Arrows, "Arrows"));
        }
        let on_points =
            directions.iter().filter(|field| !field.is_cells).map(|field| Some(field.name.clone()));
        let moves: Vec<_> = std::iter::once(None).chain(on_points).collect();

        // The same name may be there for points and cells.
        let names = |color: &Option<Shown>| match color {
            None => "Nothing".to_owned(),
            Some(color) => {
                let twice =
                    |other: &&Shown| other.label() == color.label() && other.is_cells != color.is_cells;
                let has_twin = colors.iter().flatten().any(|other| twice(&other));
                color.label() + if color.is_cells && has_twin { " (cells)" } else { "" }
            }
        };
        let mut choices = vec![
            choice("Color", colors.iter().map(names).collect(), (colors.len() > 1) as usize),
            choice("Show", styles.iter().map(|(_, name)| name.to_string()).collect(), 0),
            choice("Colors", space::PALETTES.iter().map(|(name, _)| name.to_string()).collect(), 0),
        ];
        if moves.len() > 1 {
            let names = moves.iter().map(|name| name.clone().unwrap_or_else(|| "Nothing".into()));
            choices.push(choice("Move by", names.collect(), 0));
        }
        if steps > 1 {
            let names = ["Of this step", "Of the first step"].map(String::from).to_vec();
            choices.push(choice("Range", names, 0));
        }
        let styles = styles.into_iter().map(|(style, _)| style).collect();
        let options = Options { colors, styles, has_moves: moves.len() > 1, moves, has_steps: steps > 1 };
        (options, choices)
    }

    /// Whether the first step gives the range of the colors, and all the rest.
    fn wish(&self, look: &Look) -> (Wish, bool) {
        let chosen = |choice: usize| look.chosen.get(choice).copied().unwrap_or(0);
        let wish = Wish {
            color: self.colors.get(chosen(0)).cloned().flatten(),
            style: self.styles.get(chosen(1)).copied().unwrap_or(Style::Surface),
            palette: chosen(2),
            moved_by: if self.has_moves { self.moves.get(chosen(3)).cloned().flatten() } else { None },
            slider: look.slider,
            range: None,
        };
        let is_first = self.has_steps && chosen(3 + self.has_moves as usize) == 1;
        (wish, is_first)
    }
}

fn count(number: usize, one: &str, many: &str) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    format!("{text} {}", if number == 1 { one } else { many })
}

/// What it is, below the picture.
fn about(model: &Model) -> String {
    let points = model.parts.iter().map(|mesh| mesh.points.count()).sum();
    let cells = model.parts.iter().map(|mesh| mesh.cell_count()).sum();
    let (low, high) = scene::bounds(model);
    let size = (high - low).to_array().map(|side| format!("{}", (side as f64 * 1e4).round() / 1e4));
    let kind = match &model.parts[..] {
        [one] if matches!(one.points, Points::Axes(_)) => "Grid, ",
        [_] => "",
        parts => &format!("{} parts, ", parts.len()),
    };
    let (points, cells) = (count(points, "point", "points"), count(cells, "cell", "cells"));
    format!("{kind}{points}, {cells}, {}", size.join(" × "))
}

/// The step, the choices and the slider.
type Key = (usize, Vec<usize>, Option<u32>);

struct Show<'a> {
    folder: Folder<'a>,
    steps: Vec<Step>,
    options: Options,
    kept: VecDeque<Loaded>,
    /// The first step's range of a field.
    first_range: Option<(Shown, Option<(f32, f32)>)>,
    drawn: Option<(Key, space::Scene, Seen)>,
}

impl Show<'_> {
    /// Puts a step at the front, and reads it if it is not there.
    fn load(&mut self, step: usize) -> Result<(), Trouble> {
        if let Some(at) = self.kept.iter().position(|loaded| loaded.step == step) {
            if let Some(loaded) = self.kept.remove(at) {
                self.kept.push_front(loaded);
            }
            return Ok(());
        }
        self.kept.push_front(Loaded::new(step, self.folder.load(&self.steps, step)?));
        let mut points = 0;
        let mut fits = 0;
        for loaded in &self.kept {
            points += loaded.size();
            fits += (points <= KEPT_POINTS) as usize;
        }
        self.kept.truncate(fits.max(1));
        Ok(())
    }

    fn look(&mut self, look: &Look) -> Result<Answer, Trouble> {
        let (mut wish, is_first) = self.options.wish(look);
        let uses_slider = matches!(wish.style, Style::Slice(_) | Style::Contour) || wish.moved_by.is_some();
        let key = (look.step, look.chosen.clone(), uses_slider.then_some(look.slider.to_bits()));
        if self.drawn.as_ref().is_none_or(|(old, ..)| *old != key) {
            if let Some(color) = wish.color.as_ref().filter(|_| is_first && look.step != 0) {
                if self.first_range.as_ref().is_none_or(|(old, _)| old != color) {
                    self.load(0)?;
                    let range = scene::range(&self.kept[0].model, color)?;
                    self.first_range = Some((color.clone(), range));
                }
                wish.range = self.first_range.as_ref().and_then(|(_, range)| *range);
            }
            self.load(look.step)?;
            let Loaded { model, skins, .. } = &self.kept[0];
            let drawn = scene::draw(model, skins, &wish)?;
            let scale = drawn.range.map(|(low, high)| Scale {
                name: wish.color.as_ref().map(Shown::label).unwrap_or_default(),
                low,
                high,
                colors: drawn.scene.palette.iter().step_by(17).copied().collect(),
            });
            let time = model.time.map(|time| format!("Time {time}"));
            let notes: Vec<_> = time.into_iter().chain(drawn.note).collect();
            let seen = Seen {
                about: about(model),
                note: notes.join(". "),
                legend: vec![],
                scale,
                slider: drawn.slider,
            };
            self.drawn = Some((key, drawn.scene, seen));
        }
        let Some((_, scene, seen)) = &self.drawn else {
            return Err(Trouble::Bad("nothing was drawn".into()));
        };
        let pixels = space::draw(scene, look);
        Ok(Answer::Seen { width: look.width, height: look.height, seen: seen.clone(), pixels })
    }
}

fn view(session: Session) {
    let path = session.path.to_owned();
    let beside = session.beside.map(<[String]>::to_vec);
    let folder = Folder { path: &path, beside: beside.as_deref() };
    let start = || -> Result<_, Trouble> {
        let (steps, first) = folder.steps()?;
        let model = folder.load(&steps, first)?;
        Ok((steps, first, model))
    };
    let (steps, first, model) = match start() {
        Ok(all) => all,
        Err(Trouble::Needs(name)) => return session.needs(name),
        Err(Trouble::Bad(reason)) => return session.refuse(reason.trim_end_matches('.')),
    };
    let (options, choices) = Options::new(&model, steps.len());
    let solid = Solid { steps: steps.len(), first, choices };
    let kept = VecDeque::from([Loaded::new(first, model)]);
    let mut show = Show { folder, steps, options, kept, first_range: None, drawn: None };
    session.show_solid(solid, |ask| match ask {
        Ask::Look(look) => match show.look(&look) {
            Ok(answer) => answer,
            Err(Trouble::Needs(name)) => Answer::Needs { name },
            Err(Trouble::Bad(reason)) => Answer::failed(reason),
        },
        Ask::Text { .. } => Answer::Text(Text::default()),
        _ => Answer::failed("not supported"),
    });
}

#[cfg(test)]
mod tests;
