//! Shows crystals and molecules in space: what programs for quantum chemistry and molecular dynamics read
//! and write, and what databases give.

mod model;
mod programs;
mod read;
mod rows;
#[cfg(test)]
mod samples;
mod zmatrix;

use extension::{Answer, Ask, Choice, Session, Solid, Text, serve};
use model::Style;

fn main() {
    serve(view);
}

const STYLES: [(&str, Style); 3] =
    [("Balls and sticks", Style::BallsAndSticks), ("Balls", Style::Balls), ("Sticks", Style::Sticks)];
/// How often the cell is repeated along each edge.
const CELLS: [(&str, usize); 3] = [("1", 1), ("2 × 2 × 2", 2), ("3 × 3 × 3", 3)];

fn view(session: Session) {
    let steps = match read::read(session.path) {
        Ok(steps) => steps,
        Err(reason) => return session.refuse(reason.trim_end_matches('.')),
    };
    let choice = |name: &str, options: Vec<&str>| Choice {
        name: name.into(),
        options: options.into_iter().map(String::from).collect(),
        first: 0,
    };
    let mut choices = vec![choice("Show", STYLES.map(|(name, _)| name).into())];
    if steps.iter().any(|step| step.is_periodic()) {
        choices.push(choice("Cells", CELLS.map(|(name, _)| name).into()));
    }
    let solid = Solid { steps: steps.len(), first: 0, choices };
    let mut made: Option<((usize, Vec<usize>), space::Scene)> = None;
    session.show_solid(solid, |ask| match ask {
        Ask::Look(look) => {
            let wanted = (look.step, look.chosen.clone());
            let structure = &steps[look.step];
            if made.as_ref().is_none_or(|(made, _)| *made != wanted) {
                let option = |choice: usize| look.chosen.get(choice).copied().unwrap_or(0);
                let style = STYLES.get(option(0)).map_or(Style::BallsAndSticks, |(_, style)| *style);
                let times = CELLS.get(option(1)).map_or(1, |(_, times)| *times);
                made = Some((wanted, model::scene(structure, style, times)));
            }
            let pixels = made.as_ref().map(|(_, scene)| space::draw(scene, &look)).unwrap_or_default();
            Answer::Seen { width: look.width, height: look.height, seen: model::seen(structure), pixels }
        }
        Ask::Text { .. } => Answer::Text(Text::default()),
        _ => Answer::failed("not supported"),
    });
}
