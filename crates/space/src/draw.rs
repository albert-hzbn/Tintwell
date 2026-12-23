//! Every shape is worked out for each sample of the picture that it covers, and the nearest one wins. The
//! picture is cut into bands, one for each core.

use std::thread;

use extension::Look;
use glam::{Mat3, Quat, Vec2, Vec3, vec2, vec3};

use crate::{Color, Paint, Scene};

/// For a picture that rests, each pixel gets this many samples across and down, unless that is too many.
const FINE: u32 = 2;
const MOST_SAMPLES: u64 = 24_000_000;
/// Where there is no number for a color.
const NONE: Color = [150, 150, 150];

struct Band<'a> {
    width: usize,
    /// The first and last row, of samples.
    rows: std::ops::Range<usize>,
    /// How near the shape in each sample is. Larger is nearer.
    depth: &'a mut [f32],
    /// With the opacity.
    color: &'a mut [[u8; 4]],
}

impl Band<'_> {
    /// The rows and columns of the samples whose middle may be within this, in samples.
    fn covered(&self, low: Vec2, high: Vec2) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        if !(high.y >= self.rows.start as f32
            && low.y <= self.rows.end as f32
            && high.x >= 0.
            && low.x <= self.width as f32)
        {
            return None;
        }
        let top = (low.y - 0.5).ceil().max(self.rows.start as f32) as usize;
        let bottom = ((high.y - 0.5).floor() + 1.).clamp(0., self.rows.end as f32) as usize;
        let left = (low.x - 0.5).ceil().max(0.) as usize;
        let right = ((high.x - 0.5).floor() + 1.).clamp(0., self.width as f32) as usize;
        (top < bottom && left < right).then_some((top..bottom, left..right))
    }

    #[inline]
    fn put(&mut self, x: usize, y: usize, depth: f32, color: impl FnOnce() -> Color) {
        let at = (y - self.rows.start) * self.width + x;
        if depth > self.depth[at] {
            self.depth[at] = depth;
            let [red, green, blue] = color();
            self.color[at] = [red, green, blue, 255];
        }
    }
}

/// How light a round shape is where it looks this way.
#[inline]
fn lit(color: Color, normal: Vec3, far: f32) -> Color {
    // From above on the left, and a shine half way between that and the user.
    const LIGHT: Vec3 = vec3(-0.371, 0.557, 0.743);
    const SHINE: Vec3 = vec3(-0.199, 0.298, 0.933);
    let light = (0.38 + 0.72 * normal.dot(LIGHT).max(0.)) * far;
    let shine = normal.dot(SHINE).max(0.).powi(32) * 70.;
    color.map(|c| (c as f32 * light + shine).min(255.) as u8)
}

/// The same for a surface, whose colors mean something: they are as in the palette where it looks at the
/// user, from either side.
#[inline]
fn lit_surface(color: Color, normal: Vec3) -> Color {
    let light = 0.45 + 0.55 * normal.z.abs();
    color.map(|c| (c as f32 * light) as u8)
}

struct Placed<'a> {
    scene: &'a Scene,
    /// The points of the surface, and which way it looks there.
    points: Vec<Vec3>,
    normals: Vec<Vec3>,
    turn: Mat3,
    scale: f32,
    middle: Vec2,
    /// Samples in each pixel, across.
    fine: f32,
    /// The thickness of a line, in pixels.
    line: f32,
}

impl Placed<'_> {
    /// x and y in samples from the top left, and z in samples towards the user.
    #[inline]
    fn place(&self, at: Vec3) -> Vec3 {
        let turned = self.turn * (at - self.scene.center) * self.scale;
        vec3(self.middle.x + turned.x, self.middle.y - turned.y, turned.z)
    }

    /// Things in the back are a little darker.
    fn far(&self, z: f32) -> f32 {
        1. - 0.28 * (0.5 - z / (2. * self.scene.reach * self.scale)).clamp(0., 1.)
    }

    fn draw(&self, band: &mut Band) {
        self.surface(band);
        self.sticks(band);
        self.balls(band);
        self.lines(band);
    }

    fn balls(&self, band: &mut Band) {
        for ball in &self.scene.balls {
            let at = self.place(ball.at);
            // So small that it could fall between the samples otherwise.
            let radius = (ball.radius * self.scale).max(0.75);
            let middle = at.truncate();
            let Some((rows, columns)) = band.covered(middle - radius, middle + radius) else { continue };
            let far = self.far(at.z);
            for y in rows {
                let dy = y as f32 + 0.5 - at.y;
                for x in columns.clone() {
                    let dx = x as f32 + 0.5 - at.x;
                    let rest = radius * radius - dx * dx - dy * dy;
                    if rest > 0. {
                        let z = rest.sqrt();
                        band.put(x, y, at.z + z, || lit(ball.color, vec3(dx, -dy, z) / radius, far));
                    }
                }
            }
        }
    }

    fn sticks(&self, band: &mut Band) {
        for stick in &self.scene.sticks {
            let (from, to) = (self.place(stick.from), self.place(stick.to));
            let radius = (stick.radius * self.scale).max(0.6);
            let (low, high) = (from.min(to).truncate() - radius, from.max(to).truncate() + radius);
            let Some((rows, columns)) = band.covered(low, high) else { continue };
            let along = to - from;
            let (length, flat) = (along.length(), along.truncate().length());
            // One that points at the user is hidden by what is at its end.
            if flat < 1e-3 * length || length == 0. {
                continue;
            }
            // In the plane of the picture along the stick, and how the stick leans in the plane of that and z.
            let ahead = along.truncate() / flat;
            let (level, lean) = (flat / length, along.z / length);
            let far = self.far((from.z + to.z) / 2.);
            for y in rows {
                for x in columns.clone() {
                    let d = vec2(x as f32 + 0.5, y as f32 + 0.5) - from.truncate();
                    let side = d.x * ahead.y - d.y * ahead.x;
                    let rest = radius * radius - side * side;
                    if rest <= 0. {
                        continue;
                    }
                    let height = rest.sqrt();
                    let at = (d.dot(ahead) + height * lean) / level;
                    if !(0. ..=length).contains(&at) {
                        continue;
                    }
                    let z = from.z + at * lean + height * level;
                    band.put(x, y, z, || {
                        let out = vec2(ahead.y, -ahead.x) * side - ahead * (height * lean);
                        let normal = vec3(out.x, -out.y, height * level) / radius;
                        lit(stick.colors[(at > length / 2.) as usize], normal, far)
                    });
                }
            }
        }
    }

    fn lines(&self, band: &mut Band) {
        // A little nearer than they are, so that lines on a surface are not half in it.
        let nearer = 0.002 * self.scene.reach * self.scale + self.fine;
        for line in &self.scene.lines {
            let (from, to) = (self.place(line.from), self.place(line.to));
            let half = (line.width * self.line * self.fine / 2.).max(0.5);
            let (low, high) = (from.min(to).truncate() - half, from.max(to).truncate() + half);
            let Some((rows, columns)) = band.covered(low, high) else { continue };
            let along = (to - from).truncate();
            let square = along.length_squared().max(1e-9);
            for y in rows {
                // Only the part of the row that the line comes near to.
                let columns = if along.y.abs() > 1e-3 {
                    let at = |y: f32| from.x + (y - from.y) / along.y * along.x;
                    let (a, b) = (at(y as f32 - half), at(y as f32 + 1. + half));
                    let left = (a.min(b) - half).max(columns.start as f32) as usize;
                    let right = (a.max(b) + half + 1.).clamp(0., columns.end as f32) as usize;
                    left..right
                } else {
                    columns.clone()
                };
                for x in columns {
                    let d = vec2(x as f32 + 0.5, y as f32 + 0.5) - from.truncate();
                    let part = (d.dot(along) / square).clamp(0., 1.);
                    if (d - along * part).length_squared() <= half * half {
                        band.put(x, y, from.z + (to.z - from.z) * part + nearer, || line.color);
                    }
                }
            }
        }
    }

    fn surface(&self, band: &mut Band) {
        let surface = &self.scene.surface;
        let color = |value: f32| {
            if value.is_nan() {
                NONE
            } else {
                self.scene.palette[(value.clamp(0., 1.) * 255. + 0.5) as usize]
            }
        };
        for (index, corners) in surface.triangles.iter().enumerate() {
            let corners = corners.map(|corner| corner as usize);
            let [a, b, c] = corners.map(|corner| self.points[corner]);
            let (low, high) = (a.min(b).min(c).truncate(), a.max(b).max(c).truncate());
            let Some((rows, columns)) = band.covered(low, high) else { continue };
            let area = (b - a).truncate().perp_dot((c - a).truncate());
            if area == 0. || !area.is_finite() {
                continue;
            }
            let normal = (b - a).cross(c - a).normalize_or_zero();
            let values = match &surface.paint {
                Paint::Points(values) => Some(corners.map(|corner| values[corner])),
                _ => None,
            };
            let plain = match &surface.paint {
                Paint::Triangles(values) => color(values[index]),
                _ => [188, 196, 208],
            };
            let whole = lit_surface(plain, normal);
            // The parts that the corners b and c have in each sample, and how they change along a row.
            let step = vec2((c.y - a.y) / area, -(b.y - a.y) / area);
            for y in rows {
                let start = vec2(columns.start as f32 + 0.5 - a.x, y as f32 + 0.5 - a.y);
                let first = vec2(
                    start.perp_dot((c - a).truncate()) / area,
                    (b - a).truncate().perp_dot(start) / area,
                );
                for x in columns.clone() {
                    let part = first + step * (x - columns.start) as f32;
                    let rest = 1. - part.x - part.y;
                    // The edges belong to both sides, or there would be gaps between them.
                    if part.x < -1e-5 || part.y < -1e-5 || rest < -1e-5 {
                        continue;
                    }
                    let z = a.z * rest + b.z * part.x + c.z * part.y;
                    band.put(x, y, z, || {
                        let mix = |[a, b, c]: [f32; 3]| a * rest + b * part.x + c * part.y;
                        match (values, self.normals.is_empty()) {
                            (None, true) => whole,
                            (None, false) => {
                                let [a, b, c] = corners.map(|corner| self.normals[corner]);
                                let normal = a * rest + b * part.x + c * part.y;
                                lit_surface(plain, normal.normalize_or_zero())
                            }
                            (Some(values), true) => lit_surface(color(mix(values)), normal),
                            (Some(values), false) => {
                                let [a, b, c] = corners.map(|corner| self.normals[corner]);
                                let normal = a * rest + b * part.x + c * part.y;
                                lit_surface(color(mix(values)), normal.normalize_or_zero())
                            }
                        }
                    });
                }
            }
        }
    }
}

/// The pixels as an extension sends them: blue, green, red and opacity. What is empty is transparent.
pub fn draw(scene: &Scene, look: &Look) -> Vec<u8> {
    let (width, height) = (look.width as usize, look.height as usize);
    let is_fine =
        !look.rough && look.width as u64 * look.height as u64 * (FINE * FINE) as u64 <= MOST_SAMPLES;
    let fine = if is_fine { FINE as usize } else { 1 };
    let size = vec2((width * fine) as f32, (height * fine) as f32);
    let side = size.min_element();
    let [x, y, z, w] = look.turn;
    let turn = Quat::from_xyzw(x, y, z, w);
    let turn = if turn.is_finite() && turn.length_squared() > 0. { turn.normalize() } else { Quat::IDENTITY };
    let zoom = if look.zoom.is_finite() { look.zoom.clamp(0.01, 1000.) } else { 1. };
    let mut placed = Placed {
        scene,
        points: vec![],
        normals: vec![],
        turn: Mat3::from_quat(turn * scene.turn),
        scale: side * 0.47 / scene.reach * zoom,
        middle: size / 2. + Vec2::from(look.shift) * side,
        fine: fine as f32,
        // Pictures for screens with more pixels are larger too, so the lines grow with them.
        line: (width.min(height) as f32 / 700.).clamp(1., 2.5),
    };
    placed.points = scene.surface.points.iter().map(|p| placed.place(*p)).collect();
    placed.normals = scene.surface.normals.iter().map(|n| placed.turn * *n).collect();

    let mut pixels = vec![0; width * height * 4];
    let cores = thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    // More bands than cores, because some have more in them than others.
    let rows = height.div_ceil(cores * 4).max(1);
    let bands = std::sync::Mutex::new(pixels.chunks_mut(rows * width * 4).enumerate());
    thread::scope(|scope| {
        for _ in 0..cores {
            scope.spawn(|| {
                let samples = rows * fine * width * fine;
                let (mut depth, mut color) = (vec![0.; samples], vec![[0; 4]; samples]);
                loop {
                    let next = bands.lock().expect("no band fails").next();
                    let Some((index, pixels)) = next else { return };
                    depth.fill(f32::NEG_INFINITY);
                    color.fill([0; 4]);
                    let first = index * rows * fine;
                    let count = pixels.len() / (width * 4) * fine;
                    let (depth, color) = (&mut depth[..], &mut color[..]);
                    let mut band = Band { width: width * fine, rows: first..first + count, depth, color };
                    placed.draw(&mut band);
                    finish(&color[..count * width * fine], width * fine, fine, pixels);
                }
            });
        }
    });
    pixels
}

/// Makes a pixel of each square of samples.
fn finish(samples: &[[u8; 4]], width: usize, fine: usize, pixels: &mut [u8]) {
    let (pixels, _) = pixels.as_chunks_mut::<4>();
    let columns = width / fine;
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let (x, y) = (index % columns * fine, index / columns * fine);
        let mut sum = [0u32; 4];
        for row in y..y + fine {
            for sample in &samples[row * width + x..row * width + x + fine] {
                (0..4).for_each(|i| sum[i] += sample[i] as u32);
            }
        }
        let covered = sum[3] / 255;
        if covered > 0 {
            let [red, green, blue] = [0, 1, 2].map(|i| (sum[i] / covered) as u8);
            *pixel = [blue, green, red, (sum[3] / (fine * fine) as u32) as u8];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ball, Line, Stick, Surface, palette};

    const RED: Color = [255, 0, 0];
    const BLUE: Color = [0, 0, 255];

    fn look() -> Look {
        Look {
            step: 0,
            width: 200,
            height: 200,
            turn: [0., 0., 0., 1.],
            zoom: 1.,
            shift: [0.; 2],
            rough: false,
            chosen: vec![],
            slider: 0.5,
        }
    }

    /// Red, green, blue and opacity.
    fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
        let at = (y * 200 + x) * 4;
        [pixels[at + 2], pixels[at + 1], pixels[at], pixels[at + 3]]
    }

    fn is(pixel: [u8; 4], color: Color) -> bool {
        let strongest = color.iter().position(|c| *c == 255).unwrap();
        pixel[3] == 255 && (0..3).all(|i| i == strongest || pixel[i] as i32 + 60 < pixel[strongest] as i32)
    }

    #[test]
    fn the_nearest_ball_wins_from_every_side() {
        let ball = |z, color| Ball { at: vec3(0., 0., z), radius: 0.3, color };
        let scene = Scene { balls: vec![ball(0.7, RED), ball(-0.7, BLUE)], ..Default::default() };
        let front = draw(&scene, &look());
        assert!(is(pixel(&front, 100, 100), RED));
        assert_eq!(pixel(&front, 2, 2)[3], 0, "nothing is transparent");
        let area = front.chunks(4).filter(|p| p[3] > 127).count() as f32;
        let expected = std::f32::consts::PI * (0.3f32 * 94.).powi(2);
        assert!((area / expected - 1.).abs() < 0.02, "{area} {expected}");
        // Turned half around, up, and right: z points left then.
        assert!(is(pixel(&draw(&scene, &Look { turn: [0., 1., 0., 0.], ..look() }), 100, 100), BLUE));
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let right = draw(&scene, &Look { turn: [0., half, 0., half], ..look() });
        assert!(is(pixel(&right, 166, 100), RED) && is(pixel(&right, 34, 100), BLUE));
        let down = draw(&scene, &Look { turn: [half, 0., 0., half], ..look() });
        assert!(is(pixel(&down, 100, 166), RED) && is(pixel(&down, 100, 34), BLUE));
        // Moved by a quarter of the picture and enlarged.
        let moved = draw(&scene, &Look { shift: [0.25, 0.], zoom: 2., rough: true, ..look() });
        assert!(is(pixel(&moved, 150, 100), RED) && pixel(&moved, 85, 100)[3] == 0);
    }

    #[test]
    fn cells_have_their_colors_on_smooth_surfaces_too() {
        let points = vec![vec3(-1., -1., 0.), vec3(1., -1., 0.), vec3(1., 1., 0.), vec3(-1., 1., 0.)];
        for normals in [vec![], vec![Vec3::Z; 4]] {
            let surface = Surface {
                points: points.clone(),
                triangles: vec![[0, 1, 2], [0, 2, 3]],
                normals,
                paint: Paint::Triangles(vec![1., 0.]),
            };
            // From dark blue to dark red.
            let scene = Scene { surface, palette: palette(2), reach: 1.5, ..Default::default() };
            let pixels = draw(&scene, &look());
            let (right, left) = (pixel(&pixels, 130, 110), pixel(&pixels, 70, 90));
            assert!(right[0] > 100 && right[2] < 30 && left[2] > 100 && left[0] < 30, "{right:?} {left:?}");
        }
    }

    #[test]
    fn sticks_have_two_colors_and_reach_as_far_as_they_should() {
        let stick =
            Stick { from: vec3(-0.8, 0., -0.4), to: vec3(0.8, 0., 0.4), radius: 0.1, colors: [RED, BLUE] };
        let scene = Scene { sticks: vec![stick], ..Default::default() };
        let pixels = draw(&scene, &look());
        assert!(is(pixel(&pixels, 60, 100), RED) && is(pixel(&pixels, 140, 100), BLUE));
        assert_eq!((pixel(&pixels, 60, 115)[3], pixel(&pixels, 10, 100)[3]), (0, 0));
        // Any way it lies, it hides what is behind and not what is in front.
        let ball = |z| Ball { at: vec3(0.4, 0., z), radius: 0.05, color: [0, 255, 0] };
        let scene = Scene { sticks: vec![stick], balls: vec![ball(0.4), ball(0.)], ..Default::default() };
        assert!(is(pixel(&draw(&scene, &look()), 137, 100), [0, 255, 0]));
        let back = Look { turn: [0., 1., 0., 0.], ..look() };
        let scene = Scene { sticks: vec![stick], balls: vec![ball(0.4)], ..Default::default() };
        assert!(is(pixel(&draw(&scene, &back), 62, 100), BLUE));
    }

    #[test]
    fn surfaces_have_the_colors_of_their_numbers_without_gaps() {
        let points = vec![vec3(-1., -1., 0.), vec3(1., -1., 0.), vec3(1., 1., 0.), vec3(-1., 1., 0.)];
        let triangles = vec![[0, 1, 2], [0, 2, 3]];
        let paint = Paint::Points(vec![0., 1., 1., 0.]);
        let surface = Surface { points, triangles, paint, ..Default::default() };
        let line = Line { from: vec3(-1., 0., 0.), to: vec3(1., 0., 0.), color: RED, width: 3. };
        let mut scene = Scene { surface, palette: palette(4), ..Default::default() };
        scene.fit(scene.surface.points.clone().into_iter(), 0.);
        let pixels = draw(&scene, &look());
        // Seen from the front, the colors are exactly those of the scale.
        let grays = [40, 100, 160].map(|x| pixel(&pixels, x, 60));
        for (gray, part) in grays.into_iter().zip([0.05, 0.5, 0.95]) {
            let expected = 0x18 as f32 + (0xf4 - 0x18) as f32 * part;
            assert!((gray[0] as f32 - expected).abs() < 5. && gray[3] == 255, "{gray:?} {expected}");
        }
        for y in 40..160 {
            assert!((40..160).all(|x| pixel(&pixels, x, y)[3] == 255), "a gap in row {y}");
        }
        // Lines on it are in front of it, from both sides.
        scene.lines.push(line);
        assert!(is(pixel(&draw(&scene, &look()), 100, 100), RED));
        assert!(is(pixel(&draw(&scene, &Look { turn: [0., 1., 0., 0.], ..look() }), 100, 100), RED));
        scene.surface.paint = Paint::Triangles(vec![1., f32::NAN]);
        let pixels = draw(&scene, &look());
        assert_eq!(
            (pixel(&pixels, 120, 130), pixel(&pixels, 80, 60)),
            ([244, 244, 244, 255], [150, 150, 150, 255])
        );
    }

    #[test]
    fn strange_numbers_do_no_harm() {
        let bad = vec3(f32::NAN, 1e30, f32::INFINITY);
        let ball = Ball { at: bad, radius: 1., color: RED };
        let stick = Stick { from: bad, to: Vec3::ZERO, radius: 1., colors: [RED; 2] };
        let line = Line { from: Vec3::ZERO, to: bad, color: RED, width: 1. };
        let surface = Surface {
            points: vec![bad, Vec3::ZERO, Vec3::ONE],
            triangles: vec![[0, 1, 2]],
            ..Default::default()
        };
        let mut scene = Scene {
            balls: vec![ball],
            sticks: vec![stick],
            lines: vec![line],
            surface,
            ..Default::default()
        };
        scene.fit([bad, bad].into_iter(), 0.);
        let strange = Look { zoom: f32::NAN, turn: [f32::NAN; 4], shift: [1e20, f32::NAN], ..look() };
        assert_eq!(draw(&scene, &strange).len(), 160_000);
        assert_eq!(draw(&scene, &Look { width: 1, height: 1, ..look() }).len(), 4);
    }
}
