//! Plays videos in the editor. All decoders are written in Rust.

mod container;
mod draw;
mod player;
mod sound;
mod source;
mod speaker;

use std::sync::Arc;

use extension::{Answer, Ask, Page, Session, Text, Video, serve};

use player::Player;

fn main() {
    serve(view);
}

fn view(session: Session) {
    let player = match Player::open(session.path) {
        Ok(player) => player,
        Err(reason) => return session.refuse(reason),
    };
    let video = Video { duration: (player.duration * 1000.) as u32, has_sound: player.has_sound };
    let size = Page { width: player.size.0.max(1.), height: player.size.1.max(1.) };
    // What was sent last, and in which size.
    let mut last = None;
    session.show_video(size, video, |ask| {
        match ask {
            Ask::Watch { width, height, again } => {
                if again {
                    last = None;
                }
                let size = (width.clamp(1, 8192), height.clamp(1, 8192));
                let view = player.look(size);
                let Some(picture) = view.picture else { return Answer::failed("there is no picture") };
                let is_new = last
                    .as_ref()
                    .is_none_or(|(sent, in_size)| !Arc::ptr_eq(sent, &picture) || *in_size != size);
                let (at, playing) = ((view.at * 1000.) as u32, view.playing);
                let again = view.again.map(|again| again.as_millis() as u32);
                if !is_new {
                    return Answer::Shown { width: 0, height: 0, at, playing, again, pixels: vec![] };
                }
                let pixels = match picture.draw(player.turns, size) {
                    Ok(pixels) => pixels,
                    Err(reason) => return Answer::failed(reason),
                };
                last = Some((picture, size));
                return Answer::Shown { width: size.0, height: size.1, at, playing, again, pixels };
            }
            Ask::Play { on } => player.play(on),
            Ask::Seek { to } => player.seek(to as f64 / 1000.),
            Ask::Volume { percent } => player.set_volume(percent as f32 / 100.),
            Ask::Text { .. } => return Answer::Text(Text::default()),
            _ => return Answer::failed("not supported"),
        }
        Answer::Done
    });
}
