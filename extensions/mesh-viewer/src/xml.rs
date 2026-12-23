//! The newer files, in XML, with numbers inside of it or behind it.

use std::{collections::HashMap, sync::Arc};

use crate::{
    cells::{self, Table},
    data::{Array, Coding, Kind, MOST, Pack, Result, Source, number},
    mesh::{Cells, Field, Mesh, Model, Points},
};

/// What a file has besides its own meshes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Others {
    /// Files with parts of the same time.
    pub parts: Vec<String>,
    /// Files with other times.
    pub times: Vec<(f64, String)>,
}

struct Tag {
    name: String,
    values: HashMap<String, String>,
    is_start: bool,
    is_end: bool,
    /// Where the text after it starts.
    after: usize,
}

impl Tag {
    fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn numbers(&self, name: &str) -> Vec<f64> {
        let text = self.get(name).unwrap_or_default();
        text.split_whitespace().filter_map(|word| number(word.as_bytes())).collect()
    }

    fn size(&self, name: &str) -> Result<usize> {
        let size = self.get(name).map_or(Some(0), |text| text.trim().parse::<usize>().ok());
        size.filter(|size| *size <= MOST).ok_or_else(|| "a size in the file makes no sense".into())
    }
}

fn plain(text: &str) -> String {
    let pairs = [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&amp;", "&")];
    pairs.iter().fold(text.to_owned(), |text, (from, to)| text.replace(from, to))
}

fn find(bytes: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    let rest = bytes.get(from..)?;
    rest.windows(what.len()).position(|part| part == what).map(|at| from + at)
}

/// The next tag from here on, without comments and the like.
fn next_tag(file: &[u8], mut at: usize) -> Option<Tag> {
    loop {
        at += file.get(at..)?.iter().position(|byte| *byte == b'<')?;
        if file[at..].starts_with(b"<!--") {
            at = find(file, at, b"-->")?;
        } else if matches!(file.get(at + 1), Some(b'?' | b'!')) {
            at += 1;
        } else {
            break;
        }
    }
    let mut quote = None;
    let length = file[at..].iter().position(|byte| match quote {
        Some(open) => {
            quote = quote.filter(|_| *byte != open);
            false
        }
        None if matches!(byte, b'"' | b'\'') => {
            quote = Some(*byte);
            false
        }
        None => *byte == b'>',
    })?;
    let text = String::from_utf8_lossy(&file[at + 1..at + length]).into_owned();
    let is_empty = text.ends_with('/');
    let is_close = text.starts_with('/');
    let text = text.trim_matches('/');
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    let (name, mut rest) = text.split_at(end);
    let mut values = HashMap::new();
    while let Some((name, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) else { break };
        let Some((value, after)) = after[1..].split_once(quote) else { break };
        values.insert(name.trim().to_owned(), plain(value));
        rest = after;
    }
    let name = name.trim().to_owned();
    Some(Tag { name, values, is_start: !is_close, is_end: is_close || is_empty, after: at + length + 1 })
}

/// What was read of a part until its end.
#[derive(Default)]
struct Piece {
    tag: Option<Tag>,
    /// By the element that they are in, and by name. Points and coordinates have no name of use.
    arrays: Vec<(String, String, usize, Array)>,
}

impl Piece {
    fn take(&mut self, section: &str, name: &str) -> Option<Array> {
        let at = self.arrays.iter().position(|(s, n, ..)| s == section && n == name)?;
        Some(self.arrays.remove(at).3)
    }

    /// The list of ends, and then the points of the cells, whose number the last end tells.
    fn list(&mut self, section: &str, count: usize) -> Result<(Vec<u32>, Vec<u32>)> {
        let mut offsets = vec![0];
        if count == 0 {
            return Ok((vec![], offsets));
        }
        let missing = || format!("{section} are incomplete");
        let mut ends = self.take(section, "offsets").ok_or_else(missing)?;
        ends.count = count;
        offsets.extend(ends.places()?);
        let mut connect = self.take(section, "connectivity").ok_or_else(missing)?;
        connect.count = offsets[count] as usize;
        if connect.count > MOST {
            return Err("a size in the file makes no sense".into());
        }
        Ok((connect.places()?, offsets))
    }

    /// The sides of cells of any shape, in either of the two ways that there are.
    fn sides(&mut self, kinds: &[u32]) -> Result<HashMap<u32, Vec<Vec<u32>>>> {
        let mut sides = HashMap::new();
        if !kinds.contains(&(cells::POLYHEDRON as u32)) {
            return Ok(sides);
        }
        let count = kinds.len();
        let last =
            |ends: &[u32]| ends.iter().rev().find(|end| **end != u32::MAX).copied().unwrap_or(0) as usize;
        if let (Some(mut faces), Some(mut ends)) =
            (self.take("Cells", "faces"), self.take("Cells", "faceoffsets"))
        {
            ends.count = count;
            let ends = ends.places()?;
            faces.count = last(&ends);
            let faces = faces.places()?;
            let mut start = 0;
            for (cell, end) in ends.iter().enumerate().filter(|(_, end)| **end != u32::MAX) {
                let stream = faces.get(start..*end as usize).ok_or("a cell has broken sides")?;
                sides.insert(cell as u32, cells::read_sides(stream).ok_or("a cell has broken sides")?);
                start = *end as usize;
            }
            return Ok(sides);
        }
        let mut read = |name: &str, count: usize| -> Result<Vec<u32>> {
            let mut array = self.take("Cells", name).ok_or("a cell has no sides")?;
            array.count = count;
            array.places()
        };
        let cell_ends = read("polyhedron_offsets", count)?;
        let list = read("polyhedron_to_faces", last(&cell_ends))?;
        let face_count = list.iter().max().map_or(0, |last| *last as usize + 1);
        let face_ends = read("face_offsets", face_count)?;
        let points = read("face_connectivity", last(&face_ends))?;
        let mut start = 0;
        for (cell, end) in cell_ends.iter().enumerate() {
            let faces = list.get(start..*end as usize).ok_or("a cell has broken sides")?;
            start = *end as usize;
            let side = |face: &u32| {
                let face = *face as usize;
                let from = if face == 0 { 0 } else { face_ends[face - 1] as usize };
                points.get(from..face_ends[face] as usize).map(<[u32]>::to_vec)
            };
            if !faces.is_empty() {
                let all = faces.iter().map(side).collect::<Option<Vec<_>>>();
                sides.insert(cell as u32, all.ok_or("a cell has broken sides")?);
            }
        }
        Ok(sides)
    }

    fn mesh(mut self, dataset: &str, whole: &Tag, model: &mut Model) -> Result<()> {
        let tag = self.tag.take().ok_or("a part has no size")?;
        let extent = |tag: &Tag| -> Option<[(i64, i64); 3]> {
            let name = if tag.get("Extent").is_some() { "Extent" } else { "WholeExtent" };
            let all = tag.numbers(name);
            let pair = |i: usize| Some((*all.get(i * 2)? as i64, *all.get(i * 2 + 1)? as i64));
            Some([pair(0)?, pair(1)?, pair(2)?])
        };
        let grid = || -> Result<Option<([usize; 3], [i64; 3])>> {
            let extent = extent(&tag).or_else(|| extent(whole)).ok_or("a grid has no size")?;
            if extent.iter().any(|(first, last)| last < first) {
                return Ok(None);
            }
            let size = extent.map(|(first, last)| last.saturating_sub(first).saturating_add(1) as usize);
            let total = size.iter().try_fold(1usize, |a, b| a.checked_mul(*b));
            total.filter(|total| *total <= MOST).ok_or("a size in the file makes no sense")?;
            Ok(Some((size, extent.map(|(first, _)| first))))
        };
        let (points, cells) = match dataset {
            "ImageData" | "UniformGrid" => {
                let Some((size, first)) = grid()? else { return Ok(()) };
                let three = |name: &str, otherwise: f64| {
                    let all = whole.numbers(name);
                    std::array::from_fn::<_, 3, _>(|i| all.get(i).copied().unwrap_or(otherwise))
                };
                let (origin, spacing) = (three("Origin", 0.), three("Spacing", 1.));
                let turn = whole.numbers("Direction");
                let is_straight = turn.len() != 9
                    || turn.iter().enumerate().all(|(i, v)| (v - (i % 4 == 0) as u8 as f64).abs() < 1e-9);
                if is_straight {
                    let axis = |i: usize| -> Vec<f64> {
                        (0..size[i]).map(|n| origin[i] + spacing[i] * (first[i] + n as i64) as f64).collect()
                    };
                    (model.axes([axis(0), axis(1), axis(2)]), Cells::Grid(size))
                } else {
                    let start = *model.origin.get_or_insert(origin);
                    let shift =
                        space::Vec3::from_array(std::array::from_fn(|i| (origin[i] - start[i]) as f32));
                    let step = |axis: usize, n: usize| {
                        let far = spacing[axis] * (first[axis] + n as i64) as f64;
                        space::Vec3::from_array(std::array::from_fn(|row| {
                            (turn[row * 3 + axis] * far) as f32
                        }))
                    };
                    let count = size.iter().product();
                    let at = |i: usize| {
                        let row = i / size[0];
                        shift + step(0, i % size[0]) + step(1, row % size[1]) + step(2, row / size[1])
                    };
                    (Points::List((0..count).map(at).collect()), Cells::Grid(size))
                }
            }
            "RectilinearGrid" => {
                let Some((size, _)) = grid()? else { return Ok(()) };
                let mut axes = [vec![], vec![], vec![]];
                for (axis, count) in axes.iter_mut().zip(size) {
                    let at = self.arrays.iter().position(|(section, ..)| section == "Coordinates");
                    let mut array = self.arrays.remove(at.ok_or("the grid has no coordinates")?).3;
                    array.count = count;
                    *axis = array.doubles()?;
                }
                (model.axes(axes), Cells::Grid(size))
            }
            _ => {
                let grid = if dataset == "StructuredGrid" { grid()? } else { None };
                let count = match (dataset, grid) {
                    ("StructuredGrid", None) => return Ok(()),
                    ("StructuredGrid", Some((size, _))) => size.iter().product(),
                    _ => tag.size("NumberOfPoints")?,
                };
                if count == 0 {
                    return Ok(());
                }
                let at = self.arrays.iter().position(|(section, ..)| section == "Points");
                let mut array = self.arrays.remove(at.ok_or("it has no points")?).3;
                array.count = count * 3;
                let points = model.places(&array)?;
                let cells = match (dataset, grid) {
                    (_, Some((size, _))) => Cells::Grid(size),
                    ("UnstructuredGrid", _) => {
                        let count = tag.size("NumberOfCells")?;
                        let list = self.list("Cells", count)?;
                        let mut kinds = vec![];
                        if count > 0 {
                            let mut array = self.take("Cells", "types").ok_or("its cells have no types")?;
                            array.count = count;
                            kinds = array.places()?;
                        }
                        let sides = self.sides(&kinds)?;
                        cells::join(vec![(Table::Any, list)], &kinds, sides)?
                    }
                    ("PolyData", _) => {
                        let mut lists = vec![];
                        for (section, table) in [
                            ("Verts", Table::Vertices),
                            ("Lines", Table::Lines),
                            ("Strips", Table::Strips),
                            ("Polys", Table::Polygons),
                        ] {
                            let count = tag.size(&format!("NumberOf{section}"))?;
                            lists.push((table, self.list(section, count)?));
                        }
                        cells::join(lists, &[], HashMap::new())?
                    }
                    (other, _) => return Err(format!("it has data of the kind {other}")),
                };
                (points, cells)
            }
        };
        let mut mesh = Mesh::new(points, cells, vec![])?;
        let (on_points, on_cells) = (mesh.points.count(), mesh.cell_count());
        let fields = self.arrays.into_iter().filter_map(|(section, name, width, mut array)| {
            let is_cells = match section.as_str() {
                "PointData" => false,
                "CellData" => true,
                _ => return None,
            };
            array.count = width.checked_mul(if is_cells { on_cells } else { on_points })?;
            Some(Field { name, is_cells, width, array })
        });
        mesh = Mesh::new(mesh.points, mesh.cells, fields.collect())?;
        model.parts.push(mesh);
        Ok(())
    }
}

/// Adds the meshes of a file to a model, and says which other files belong to it.
pub fn read(file: Arc<Vec<u8>>, model: &mut Model) -> Result<Others> {
    let mut others = Others::default();
    // Behind this are only bytes.
    let behind = find(&file, 0, b"<AppendedData").and_then(|at| Some((at, next_tag(&file, at)?)));
    let (end, appended) = match behind {
        Some((at, tag)) => {
            let is_base64 = tag.get("encoding") != Some("raw");
            let start = find(&file, tag.after, b"_").ok_or("the file ends too early")? + 1;
            (at, Some((start, is_base64)))
        }
        None => (file.len(), None),
    };
    let mut coding = Coding { is_big: false, is_wide: false, pack: Pack::None };
    let mut open: Vec<String> = vec![];
    let mut dataset = None;
    let mut piece: Option<Piece> = None;
    let mut kind = String::new();
    let mut at = 0;
    while let Some(tag) = next_tag(&file, at).filter(|tag| tag.after <= end) {
        at = tag.after;
        if !tag.is_start {
            open.pop();
            if tag.name == "Piece"
                && let (Some(piece), Some(whole)) = (piece.take(), &dataset)
            {
                piece.mesh(&kind, whole, model)?;
            }
            continue;
        }
        let parent = open.last().map_or("", String::as_str).to_owned();
        if !tag.is_end {
            open.push(tag.name.clone());
        }
        match tag.name.as_str() {
            "VTKFile" => {
                kind = tag.get("type").unwrap_or_default().to_owned();
                coding.is_big = tag.get("byte_order") == Some("BigEndian");
                coding.is_wide = tag.get("header_type") == Some("UInt64");
                coding.pack = match tag.get("compressor").unwrap_or_default() {
                    "" => Pack::None,
                    "vtkZLibDataCompressor" => Pack::Zlib,
                    "vtkLZ4DataCompressor" => Pack::Lz4,
                    other => return Err(format!("it is packed with {other}, which is not supported")),
                };
            }
            name if parent == "VTKFile" && name == kind => dataset = Some(tag),
            "Piece" => match tag.get("Source") {
                Some(source) => others.parts.push(source.to_owned()),
                None => {
                    let is_empty = tag.is_end;
                    piece = Some(Piece { tag: Some(tag), arrays: vec![] });
                    if is_empty {
                        piece = None;
                    }
                }
            },
            "DataSet" => {
                let Some(name) = tag.get("file") else { continue };
                if kind == "Collection" {
                    let time = tag.numbers("timestep").first().copied().unwrap_or(0.);
                    others.times.push((time, name.to_owned()));
                } else {
                    others.parts.push(name.to_owned());
                }
            }
            "DataArray" | "Array" => {
                let Some(number_kind) = Kind::from_xml(tag.get("type").unwrap_or_default()) else { continue };
                let source = match tag.get("format").unwrap_or("ascii") {
                    "ascii" => {
                        let length = file[at..end].iter().position(|byte| *byte == b'<').unwrap_or(end - at);
                        Source::Text(at..at + length)
                    }
                    "appended" => {
                        let (start, is_base64) = appended.ok_or("its numbers are missing")?;
                        let from = start.saturating_add(tag.size("offset")?);
                        Source::Sized { from, is_base64, coding }
                    }
                    _ => Source::Sized { from: at, is_base64: true, coding },
                };
                let width = tag.size("NumberOfComponents")?.max(1);
                let name = tag.get("Name").unwrap_or_default().to_owned();
                let mut array = Array { file: file.clone(), source, kind: number_kind, count: 1 };
                if parent == "FieldData" {
                    if name.to_ascii_lowercase().contains("time") && tag.get("NumberOfTuples") != Some("0") {
                        model.time = array.doubles().ok().and_then(|all| all.first().copied()).or(model.time);
                    }
                } else if let Some(piece) = &mut piece {
                    array.count = 0;
                    piece.arrays.push((parent, name, width, array));
                }
            }
            _ => {}
        }
    }
    if kind.is_empty() {
        return Err("this is not a VTK file".into());
    }
    Ok(others)
}
