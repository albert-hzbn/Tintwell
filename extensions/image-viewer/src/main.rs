//! Shows images in the editor. All decoders are written in Rust.

mod decode;
mod draw;

use extension::{Answer, Ask, Page, Session, Text, serve};

use decode::Content;

fn main() {
    serve(view);
}

fn view(session: Session) {
    let data = match std::fs::read(session.path) {
        Ok(data) => data,
        Err(error) => return session.refuse(error),
    };
    let ending = session.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut content = match decode::read(data, &ending) {
        Ok(content) => content,
        Err(reason) => return session.refuse(reason),
    };
    let ((width, height), frames) = match &content {
        Content::Still(image) => ((image.width() as f32, image.height() as f32), vec![]),
        Content::Moving(movie) => ((movie.size.0 as f32, movie.size.1 as f32), movie.stays.clone()),
        Content::Drawing(tree) => ((tree.size().width(), tree.size().height()), vec![]),
    };
    session.show_picture(Page { width, height }, frames, |ask| match ask {
        Ask::Draw { page, width, height } => {
            let size = (width.clamp(1, 8192), height.clamp(1, 8192));
            let drawn = match &mut content {
                Content::Still(image) => draw::image(image, size),
                Content::Moving(movie) => movie.frame(page).and_then(|frame| draw::image(frame, size)),
                Content::Drawing(tree) => draw::drawing(tree, size),
            };
            match drawn {
                Ok(pixels) => Answer::Drawn { width: size.0, height: size.1, pixels },
                Err(reason) => Answer::failed(reason),
            }
        }
        Ask::Text { .. } => Answer::Text(Text::default()),
        _ => Answer::failed("not supported"),
    });
}
