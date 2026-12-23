#!/bin/sh
# Starts a new extension that works: it shows the bytes of a file as gray dots, and has a test.
# Usage: tools/extensions/new.sh ID NAME DESCRIPTION ENDING
#   e.g. tools/extensions/new.sh table-viewer "Table Viewer" "Shows tables" csv
set -eu
cd "$(dirname "$0")/../.."
[ $# = 4 ] || { sed -n 2,4p "$0" >&2; exit 1; }
id=$1 name=$2 about=$3 ending=$4
case $id in *[!a-z0-9-]* | -* | '') echo "The ID has only lowercase letters, digits and dashes." >&2; exit 1 ;; esac
case $ending in *[!a-z0-9]* | '') echo "The ending has only lowercase letters and digits, without a dot." >&2; exit 1 ;; esac
case $name$about in *[\"\\]*) echo "The name and the description must not have quotes or backslashes." >&2; exit 1 ;; esac
folder=extensions/$id
[ -e "$folder" ] && { echo "$folder is there already." >&2; exit 1; }
mkdir -p "$folder/src" "$folder/tests"

cat > "$folder/Cargo.toml" <<END
[package]
name = "$id"
version = "1.0.0"
edition.workspace = true
license.workspace = true

[dependencies]
extension.workspace = true

[dev-dependencies]
testing.workspace = true
END

cat > "$folder/extension.json" <<END
{
  "id": "$id",
  "name": "$name",
  "version": "1.0.0",
  "description": "$about",
  "program": "$id",
  "protocol": 1,
  "opens": ["$ending"]
}
END

cat > "$folder/src/main.rs" <<END
//! $about.

use extension::{Answer, Ask, Page, Session, Text, serve};

/// How many dots are in a row.
const COLUMNS: usize = 64;

fn main() {
    serve(view);
}

/// Runs once for each file, on a thread of its own.
fn view(session: Session) {
    let data = match std::fs::read(session.path) {
        Ok(data) if data.is_empty() => return session.refuse("the file is empty"),
        Ok(data) => data,
        Err(error) => return session.refuse(error),
    };
    let rows = data.len().div_ceil(COLUMNS);
    let size = Page { width: COLUMNS as f32, height: rows as f32 };
    session.show_picture(size, vec![], |ask| match ask {
        Ask::Draw { width, height, .. } => {
            let (width, height) = (width.clamp(1, 8192), height.clamp(1, 8192));
            Answer::Drawn { width, height, pixels: draw(&data, rows, width as usize, height as usize) }
        }
        Ask::Text { .. } => Answer::Text(Text::default()),
        _ => Answer::failed("not supported"),
    });
}

/// Blue, green, red and opacity of each pixel, row by row.
fn draw(data: &[u8], rows: usize, width: usize, height: usize) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let at = y * rows / height * COLUMNS + x * COLUMNS / width;
            let gray = data.get(at).copied().unwrap_or(0);
            pixels.extend([gray, gray, gray, 255]);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_become_dots() {
        let mut data = vec![0; COLUMNS + 1];
        data[COLUMNS] = 200;
        let pixels = draw(&data, 2, COLUMNS, 2);
        assert_eq!(pixels[..4], [0, 0, 0, 255]);
        assert_eq!(pixels[COLUMNS * 4..][..4], [200, 200, 200, 255]);
    }
}
END

cat > "$folder/tests/window.rs" <<END
//! Drives the editor's real window with the real extension.
#![cfg(target_os = "linux")]

use testing::Extension;

const EXTENSION: Extension = Extension {
    id: "$id",
    program: env!("CARGO_BIN_EXE_$id"),
    manifest: include_str!("../extension.json"),
};

#[test]
fn a_file_is_shown() {
    let mut t = EXTENSION.with("shown", "file.$ending", &[200; 4096]);
    t.wait_for_pages();
    assert!(t.count(|p| p[..3] == [200; 3]) > 4096);
}

#[test]
fn a_file_that_cannot_be_shown_says_why() {
    let mut t = EXTENSION.with("empty", "file.$ending", b"");
    t.wait("the reason", |t| t.view(|v| v.problem().is_some()) == Some(true));
}
END

cargo metadata --format-version 1 >/dev/null
python3 tools/extensions/licenses.py "$id"
UPDATE=1 cargo test --quiet -p testing --test structure the_list_of_modules >/dev/null
cat <<END

$folder works. Try it:
  tools/check.sh $id
  tools/extensions/build.sh dev, then target/debug/tintwell, and View > Extensions
Then change src/main.rs, and describe the extension in README.md and STATUS.md.
docs/extensions.md has the other ways to show a file.
END
