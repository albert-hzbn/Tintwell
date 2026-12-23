//! Files that end in `.vtk`: lines with keywords, and numbers as text or bytes after them.

use std::{collections::HashMap, sync::Arc};

use crate::{
    cells::{self, Part, Table},
    data::{Array, Kind, MOST, Result, Source},
    mesh::{Cells, Field, Mesh, Model},
};

struct Reader {
    file: Arc<Vec<u8>>,
    at: usize,
    is_binary: bool,
}

impl Reader {
    fn line(&mut self) -> Option<String> {
        let rest = self.file.get(self.at..).filter(|rest| !rest.is_empty())?;
        let end = rest.iter().position(|byte| *byte == b'\n').unwrap_or(rest.len());
        self.at += end + 1;
        Some(String::from_utf8_lossy(&rest[..end.min(1000)]).trim().to_owned())
    }

    /// The words of the next line that has any.
    fn words(&mut self) -> Option<Vec<String>> {
        loop {
            let line = self.line()?;
            if !line.is_empty() {
                return Some(line.split_whitespace().map(str::to_owned).collect());
            }
        }
    }

    /// Goes over so many numbers, and remembers where they are.
    fn array(&mut self, kind: &str, count: usize) -> Result<Array> {
        let kind = Kind::from_legacy(kind).ok_or_else(|| format!("it has numbers of the kind {kind}"))?;
        let early = || "the file ends too early".to_owned();
        if count > MOST {
            return Err("a size in the file makes no sense".into());
        }
        let start = self.at;
        let source = if self.is_binary {
            self.at = start + kind.bytes(count);
            if self.at > self.file.len() {
                return Err(early());
            }
            Source::Plain(start..self.at)
        } else {
            let mut left = count;
            let mut is_word = false;
            let mut end = start.min(self.file.len());
            for byte in &self.file[end..] {
                let is_space = byte.is_ascii_whitespace();
                if is_word && is_space {
                    left -= 1;
                }
                is_word = !is_space;
                if left == 0 {
                    break;
                }
                end += 1;
            }
            if left > is_word as usize {
                return Err(early());
            }
            self.at = end;
            Source::Text(start..end)
        };
        Ok(Array { file: self.file.clone(), source, kind, count })
    }

    /// Cells in either of the two ways: with the number of points before each, or with a list of ends.
    fn cells(&mut self, words: &[String]) -> Result<(Vec<u32>, Vec<u32>)> {
        let (first, second) = (size(words, 1)?, size(words, 2)?);
        let place = self.at;
        let next = self.words().unwrap_or_default();
        if next.first().is_some_and(|word| word.eq_ignore_ascii_case("OFFSETS")) {
            let offsets = self.array(next.get(1).map_or("", |s| s), first)?.places()?;
            let next = self.words().unwrap_or_default();
            let connect = self.array(next.get(1).map_or("", |s| s), second)?.places()?;
            return Ok((connect, if offsets.is_empty() { vec![0] } else { offsets }));
        }
        self.at = place;
        let all = self.array("int", second)?.places()?;
        let (mut connect, mut offsets) = (Vec::with_capacity(second), Vec::with_capacity(first + 1));
        offsets.push(0);
        let mut at = 0;
        for _ in 0..first {
            let count = *all.get(at).ok_or("a list of cells is too short")? as usize;
            let points = all.get(at + 1..at.saturating_add(1).saturating_add(count));
            connect.extend(points.ok_or("a list of cells is too short")?);
            offsets.push(connect.len() as u32);
            at += 1 + count;
        }
        Ok((connect, offsets))
    }
}

fn size(words: &[String], index: usize) -> Result<usize> {
    let size = words.get(index).and_then(|word| word.parse::<usize>().ok()).filter(|size| *size <= MOST);
    size.ok_or_else(|| "a size in the file makes no sense".into())
}

fn three<T: std::str::FromStr>(words: &[String]) -> Result<[T; 3]> {
    let mut all = words.iter().skip(1).filter_map(|word| word.parse().ok());
    let mut next = || all.next().ok_or_else(|| format!("{} needs three numbers", words[0]));
    Ok([next()?, next()?, next()?])
}

/// Names have `%20` instead of a space.
fn name(word: &str) -> String {
    let mut bytes = vec![];
    let mut rest = word.as_bytes();
    while let [first, after @ ..] = rest {
        let code = after.get(..2).and_then(|two| std::str::from_utf8(two).ok());
        match code.and_then(|two| u8::from_str_radix(two, 16).ok()).filter(|_| *first == b'%') {
            Some(byte) => {
                bytes.push(byte);
                rest = &after[2..];
            }
            None => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn read(file: Arc<Vec<u8>>, model: &mut Model) -> Result<()> {
    let mut reader = Reader { file, at: 0, is_binary: false };
    if !reader.line().is_some_and(|line| line.to_ascii_lowercase().starts_with("# vtk datafile")) {
        return Err("this is not a VTK file".into());
    }
    reader.line();
    reader.is_binary = reader.words().is_some_and(|words| words[0].eq_ignore_ascii_case("BINARY"));

    let mut dataset = String::new();
    let mut grid = [1usize; 3];
    let (mut origin, mut spacing) = ([0.; 3], [1.; 3]);
    let mut axes: [Vec<f64>; 3] = [vec![0.], vec![0.], vec![0.]];
    let mut points = None;
    let mut lists: Vec<Part> = vec![];
    let mut kinds: Vec<u32> = vec![];
    let mut fields: Vec<Field> = vec![];
    // Whether numbers are for cells, and how many of these there are.
    let mut target: Option<(bool, usize)> = None;
    while let Some(words) = reader.words() {
        let word = |index: usize| words.get(index).map_or("", |word| word.as_str());
        let keyword = word(0).to_ascii_uppercase();
        let mut add = |name: String, width: usize, array: Array| {
            if let Some((is_cells, _)) = target {
                fields.push(Field { name, is_cells, width, array });
            }
        };
        let count = target.map_or(0, |(_, count)| count);
        match keyword.as_str() {
            "DATASET" => dataset = word(1).to_ascii_uppercase(),
            "DIMENSIONS" => grid = three(&words)?,
            "ORIGIN" => origin = three(&words)?,
            "SPACING" | "ASPECT_RATIO" => spacing = three(&words)?,
            "X_COORDINATES" | "Y_COORDINATES" | "Z_COORDINATES" => {
                let axis = (keyword.as_bytes()[0] - b'X') as usize;
                axes[axis] = reader.array(word(2), size(&words, 1)?)?.doubles()?;
            }
            "POINTS" => {
                let array = reader.array(word(2), size(&words, 1)?.saturating_mul(3))?;
                points = Some(model.places(&array)?);
            }
            "CELLS" => lists.push((Table::Any, reader.cells(&words)?)),
            "VERTICES" => lists.push((Table::Vertices, reader.cells(&words)?)),
            "LINES" => lists.push((Table::Lines, reader.cells(&words)?)),
            "POLYGONS" => lists.push((Table::Polygons, reader.cells(&words)?)),
            "TRIANGLE_STRIPS" => lists.push((Table::Strips, reader.cells(&words)?)),
            "CELL_TYPES" => kinds = reader.array("int", size(&words, 1)?)?.places()?,
            "POINT_DATA" => target = Some((false, size(&words, 1)?)),
            "CELL_DATA" => target = Some((true, size(&words, 1)?)),
            "SCALARS" => {
                let width = word(3).parse().unwrap_or(1).clamp(1, 1000);
                let place = reader.at;
                if !reader.words().is_some_and(|words| words[0].eq_ignore_ascii_case("LOOKUP_TABLE")) {
                    reader.at = place;
                }
                add(name(word(1)), width, reader.array(word(2), count * width)?);
            }
            "VECTORS" | "NORMALS" => add(name(word(1)), 3, reader.array(word(2), count * 3)?),
            "TENSORS" => add(name(word(1)), 9, reader.array(word(2), count * 9)?),
            "TENSORS6" => add(name(word(1)), 6, reader.array(word(2), count * 6)?),
            "TEXTURE_COORDINATES" => {
                reader.array(word(3), count * size(&words, 2)?.min(3))?;
            }
            "COLOR_SCALARS" => {
                let kind = if reader.is_binary { "unsigned_char" } else { "float" };
                reader.array(kind, count * size(&words, 2)?.min(4))?;
            }
            "LOOKUP_TABLE" => {
                let kind = if reader.is_binary { "unsigned_char" } else { "float" };
                reader.array(kind, size(&words, 2)?.saturating_mul(4))?;
            }
            "GLOBAL_IDS" | "PEDIGREE_IDS" => {
                reader.array(word(2), count)?;
            }
            "FIELD" => {
                for _ in 0..size(&words, 2)? {
                    let mut words = reader.words().ok_or("the file ends too early")?;
                    if words[0].eq_ignore_ascii_case("METADATA") {
                        while reader.line().is_some_and(|line| !line.is_empty()) {}
                        words = reader.words().ok_or("the file ends too early")?;
                    }
                    let word = |index: usize| words.get(index).map_or("", |word| word.as_str());
                    let (width, count) = (size(&words, 1)?, size(&words, 2)?);
                    if Kind::from_legacy(word(3)).is_none() && !reader.is_binary {
                        // Texts, one in each line.
                        (0..width.saturating_mul(count)).try_for_each(|_| reader.line().map(|_| ()));
                        continue;
                    }
                    let array = reader.array(word(3), width.saturating_mul(count))?;
                    if target.is_none() && width * count == 1 && word(0).to_ascii_lowercase().contains("time")
                    {
                        model.time = array.doubles()?.first().copied();
                    }
                    if let Some((is_cells, _)) = target {
                        fields.push(Field { name: name(word(0)), is_cells, width, array });
                    }
                }
            }
            "METADATA" => while reader.line().is_some_and(|line| !line.is_empty()) {},
            // Something newer. What was read until now may be enough.
            _ => {
                if points.is_none() && fields.is_empty() {
                    return Err(format!("the line “{}” is not understood", words.join(" ")));
                }
                break;
            }
        }
    }

    let is_huge =
        |grid: [usize; 3]| grid.iter().try_fold(1usize, |a, b| a.checked_mul(*b)).is_none_or(|n| n > MOST);
    if is_huge(grid) {
        return Err("a size in the file makes no sense".into());
    }
    let (points, cells) = match dataset.as_str() {
        "STRUCTURED_POINTS" => {
            let axis = |i: usize| (0..grid[i]).map(|n| origin[i] + spacing[i] * n as f64).collect();
            (model.axes([axis(0), axis(1), axis(2)]), Cells::Grid(grid))
        }
        "RECTILINEAR_GRID" => (model.axes(axes), Cells::Grid(grid)),
        "STRUCTURED_GRID" => (points.ok_or("it has no points")?, Cells::Grid(grid)),
        "UNSTRUCTURED_GRID" | "POLYDATA" => {
            let points = points.ok_or("it has no points")?;
            let mut sides = HashMap::new();
            if let Some((Table::Any, (connect, offsets))) = lists.first_mut() {
                sides = cells::take_sides(connect, offsets, &kinds)?;
            }
            (points, cells::join(lists, &kinds, sides)?)
        }
        "" => return Err("it has no data".into()),
        other => return Err(format!("it has data of the kind {other}")),
    };
    model.parts.push(Mesh::new(points, cells, fields)?);
    Ok(())
}
