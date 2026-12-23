//! Reads files that VTK wrote, and compares them with what VTK itself says about them. `make.py` in
//! `tests/fixtures` made both.

use std::path::{Path, PathBuf};

use super::*;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn load(path: &Path) -> Result<Model, Trouble> {
    let folder = Folder { path, beside: None };
    let (steps, first) = folder.steps()?;
    folder.load(&steps, first)
}

fn area(scene: &space::Scene) -> f64 {
    let surface = &scene.surface;
    let of = |three: &[u32; 3]| {
        let [a, b, c] = three.map(|i| surface.points[i as usize]);
        (b - a).cross(c - a).length() as f64 / 2.
    };
    surface.triangles.iter().map(of).sum()
}

fn wish(style: Style, color: Option<Shown>) -> Wish {
    Wish { color, style, palette: 0, moved_by: None, slider: 0.5, range: None }
}

/// Each line of the list has a file, points, cells, the area of its outside, that of a slice in the middle
/// across x, that of the contour in the middle of the field `p`, and the lowest and highest `p`.
#[test]
fn everything_is_as_vtk_says() {
    let list = std::fs::read_to_string(fixtures().join("expected.txt")).unwrap();
    let mut wrong = vec![];
    for line in list.lines() {
        let mut words = line.split_whitespace();
        let name = words.next().unwrap();
        let numbers: Vec<f64> = words.map(|word| word.parse().unwrap()).collect();
        let model = match load(&fixtures().join(name)) {
            Ok(model) => model,
            Err(trouble) => {
                wrong.push(format!("{name}: {trouble:?}"));
                continue;
            }
        };
        let skins: Vec<Skin> = model.parts.iter().map(Skin::new).collect();
        let color = scene::colors(&model).into_iter().find(|color| color.name == "p" && !color.is_cells);
        let of = |style| area(&scene::draw(&model, &skins, &wish(style, color.clone())).unwrap().scene);
        let range = color.as_ref().and_then(|color| scene::range(&model, color).unwrap()).unwrap_or((0., 0.));
        let points = model.parts.iter().map(|mesh| mesh.points.count()).sum::<usize>() as f64;
        let hidden = |mesh: &mesh::Mesh| (0..mesh.cell_count()).filter(|cell| mesh.is_hidden(*cell)).count();
        let cells = model.parts.iter().map(|mesh| mesh.cell_count() - hidden(mesh)).sum::<usize>() as f64;
        let found = [
            points,
            cells,
            of(Style::Surface),
            of(Style::Slice(0)),
            of(Style::Contour),
            range.0 as f64,
            range.1 as f64,
        ];
        for (index, (found, wanted)) in found.iter().zip(&numbers).enumerate() {
            // Cells are cut into tetrahedra in more than one way, so a contour is only nearly the same.
            // Curved ones are drawn between their corners, and VTK also looks at the points on their edges.
            let limit = match index {
                4 if name.contains("curved.vtu") => 0.03,
                4 => 0.02,
                _ => 1e-4,
            };
            if (found - wanted).abs() > limit * wanted.abs().max(1e-3) {
                let what = ["points", "cells", "outside", "slice", "contour", "lowest", "highest"][index];
                wrong.push(format!("{name}: {what} is {found} and not {wanted}"));
            }
        }
    }
    assert!(list.lines().count() > 25 && wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn files_in_parts() {
    let model = load(&fixtures().join("parts.pvti")).unwrap();
    let cells: usize = model.parts.iter().map(|mesh| mesh.cell_count()).sum();
    assert_eq!((model.parts.len(), cells), (2, 8 * 4 * 4));
    let (low, high) = scene::bounds(&model);
    assert!((high - low - space::vec3(4., 1.6, 1.2)).length() < 1e-5, "{low} {high}");
    let model = load(&fixtures().join("blocks.vtm")).unwrap();
    assert_eq!(model.parts.iter().map(|mesh| mesh.cell_count()).collect::<Vec<_>>(), [12, 672]);
}

#[test]
fn steps_and_their_times() {
    let path = fixtures().join("run.pvd");
    let folder = Folder { path: &path, beside: None };
    let (steps, first) = folder.steps().unwrap();
    assert_eq!((steps.len(), first), (3, 0));
    assert_eq!(folder.load(&steps, 2).unwrap().time, Some(0.5));
    // Several files may be parts of the same time.
    let folder_of_two = std::env::temp_dir().join(format!("mesh-viewer-{}", std::process::id()));
    std::fs::create_dir_all(&folder_of_two).unwrap();
    for name in ["run_0.vtu", "run_1.vtu"] {
        std::fs::copy(fixtures().join(name), folder_of_two.join(name)).unwrap();
    }
    let part = |time, name| format!("<DataSet timestep=\"{time}\" file=\"{name}\"/>");
    let list = [part("0", "run_0.vtu"), part("0", "run_1.vtu"), part("1", "run_0.vtu")].concat();
    let path = folder_of_two.join("two.pvd");
    std::fs::write(&path, format!("<VTKFile type=\"Collection\"><Collection>{list}</Collection></VTKFile>"))
        .unwrap();
    let folder = Folder { path: &path, beside: None };
    let (steps, _) = folder.steps().unwrap();
    assert_eq!((steps.len(), folder.load(&steps, 0).unwrap().parts.len()), (2, 2));
    std::fs::remove_dir_all(folder_of_two).unwrap();
    // The same files by their numbers.
    let path = fixtures().join("run_1.vtu");
    let folder = Folder { path: &path, beside: None };
    let (steps, first) = folder.steps().unwrap();
    assert_eq!((steps.len(), first), (3, 1));
    // On a host, each file has to be fetched first.
    let path = Path::new("/nowhere/run.pvtu");
    let names = ["run.pvtu".to_owned()];
    let folder = Folder { path, beside: Some(&names) };
    let (steps, _) = folder.steps().unwrap();
    assert_eq!(folder.load(&steps, 0).unwrap_err(), Trouble::Needs("run.pvtu".into()));
}

#[test]
fn fields_have_all_their_parts() {
    let model = load(&fixtures().join("beam.vtu")).unwrap();
    let names: Vec<String> = scene::colors(&model).iter().map(Shown::label).collect();
    for name in ["p", "displacement, length", "displacement Z", "stress, von Mises", "stress XY", "material"]
    {
        assert!(names.iter().any(|other| other == name), "{name} is missing in {names:?}");
    }
    let (options, choices) = Options::new(&model, 3);
    assert_eq!(
        choices.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["Color", "Show", "Colors", "Move by", "Range"]
    );
    // Every choice can be drawn.
    let skins: Vec<Skin> = model.parts.iter().map(Skin::new).collect();
    for color in &options.colors {
        for style in &options.styles {
            for moved_by in &options.moves {
                let wish = Wish { moved_by: moved_by.clone(), ..wish(*style, color.clone()) };
                let drawn = scene::draw(&model, &skins, &wish).unwrap();
                assert!(drawn.scene.reach > 0. && drawn.scene.reach.is_finite());
                let surface = &drawn.scene.surface;
                let count = surface.points.len();
                assert_eq!(surface.normals.len(), count);
                assert!(surface.triangles.iter().flatten().all(|i| (*i as usize) < count));
                match &surface.paint {
                    space::Paint::Points(all) => assert_eq!(all.len(), count),
                    space::Paint::Triangles(all) => assert_eq!(all.len(), surface.triangles.len()),
                    space::Paint::Plain => {}
                }
            }
        }
    }
}

/// Changes and cuts files in many places. None may crash, or take forever.
#[test]
fn damaged_files_are_refused() {
    let mut state = 7u64;
    let mut random = |most: usize| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as usize % most.max(1)
    };
    let mut shown = 0;
    for entry in std::fs::read_dir(fixtures()).unwrap() {
        let path = entry.unwrap().path();
        if ["py", "txt", "pvd"].iter().any(|ending| path.extension().is_some_and(|e| e == *ending))
            || path.is_dir()
        {
            continue;
        }
        let whole = std::fs::read(&path).unwrap();
        for round in 0..60 {
            let mut content = whole.clone();
            match round % 3 {
                0 => content.truncate(random(whole.len())),
                1 => (0..3).for_each(|_| content[random(whole.len())] = random(256) as u8),
                _ => {
                    // Another digit is the most likely to give wrong sizes.
                    let digits: Vec<_> =
                        (0..content.len()).filter(|i| content[*i].is_ascii_digit()).collect();
                    (0..3).for_each(|_| content[digits[random(digits.len())]] = b'0' + random(10) as u8);
                }
            }
            let mut model = Model::default();
            let content = std::sync::Arc::new(content);
            let result = match whole[0] {
                b'<' => xml::read(content, &mut model).map(|_| ()),
                _ => legacy::read(content, &mut model),
            };
            if result.is_err()
                || model.parts.is_empty()
                || model.parts.iter().any(|m| m.points.count() > 1 << 22)
            {
                continue;
            }
            let skins: Vec<Skin> = model.parts.iter().map(Skin::new).collect();
            for color in scene::colors(&model).into_iter().take(3) {
                for style in [Style::Edges, Style::Slice(1), Style::Contour, Style::Arrows] {
                    let _ = scene::draw(&model, &skins, &wish(style, Some(color.clone())));
                }
            }
            shown += 1;
        }
    }
    println!("{shown} damaged files were shown");
}

/// How long a large file takes: `VTK=path cargo test --release -p mesh-viewer -- --ignored --nocapture`.
#[test]
#[ignore = "needs a file"]
fn a_large_file() {
    let path = PathBuf::from(std::env::var("VTK").unwrap());
    let time = |what: &str, start: std::time::Instant| println!("{what}: {:?}", start.elapsed());
    let start = std::time::Instant::now();
    let model = load(&path).unwrap();
    time("reading", start);
    let start = std::time::Instant::now();
    let skins: Vec<Skin> = model.parts.iter().map(Skin::new).collect();
    time("outside", start);
    let color = scene::colors(&model).into_iter().next();
    for style in [Style::Surface, Style::Edges, Style::Slice(1), Style::Contour] {
        let start = std::time::Instant::now();
        let drawn = scene::draw(&model, &skins, &wish(style, color.clone())).unwrap();
        time(&format!("{style:?} with {} triangles", drawn.scene.surface.triangles.len()), start);
        let look = Look {
            step: 0,
            width: 1600,
            height: 1000,
            turn: [0., 0., 0., 1.],
            zoom: 1.,
            shift: [0.; 2],
            rough: true,
            chosen: vec![],
            slider: 0.5,
        };
        let start = std::time::Instant::now();
        space::draw(&drawn.scene, &look);
        time("  drawing while it turns", start);
    }
}
