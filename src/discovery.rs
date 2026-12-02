use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{
        canvas::{Canvas, Circle, Line as Bond, Points},
        Block, BorderType, Borders, Widget,
    },
};
use std::sync::OnceLock;

type Point = [f64; 3];
const H: f64 = 258.0;
const ANCHOR: Point = [81.0, 5.0, 7.0];
const BACK: Color = Color::Rgb(18, 23, 32);
const GOLD: Color = Color::Rgb(250, 201, 116);
const TEAL: [f64; 3] = [88.0, 207.0, 178.0];
struct Scene {
    protein: Vec<(Point, f64, Point)>,
    atoms: Vec<Point>,
    bonds: Vec<(usize, usize)>,
    contacts: Vec<(usize, usize)>,
}
#[derive(Debug, PartialEq)]
struct State {
    travel: f64,
    contact: f64,
    pulse: f64,
    label: &'static str,
}
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
fn state(seconds: f64) -> State {
    let phase = seconds.rem_euclid(8.0) / 8.0;
    let travel = if phase < 0.20 {
        0.0
    } else if phase < 0.45 {
        ease((phase - 0.20) / 0.25)
    } else if phase < 0.72 {
        1.0
    } else if phase < 0.96 {
        1.0 - ease((phase - 0.72) / 0.24)
    } else {
        0.0
    };
    let contact = smooth((phase - 0.45) / 0.05) * (1.0 - smooth((phase - 0.72) / 0.06));
    let pulse = contact
        * ((-((phase - 0.515) / 0.021).powi(2)).exp()
            + 0.68 * (-((phase - 0.60) / 0.024).powi(2)).exp());
    let label = if !(0.20..0.96).contains(&phase) {
        "EXPLORING"
    } else if phase < 0.45 {
        "APPROACH"
    } else if phase < 0.72 {
        "BOUND"
    } else {
        "RELEASE"
    };
    State {
        travel,
        contact,
        pulse,
        label,
    }
}
fn rotate([x, y, z]: Point, [yaw, pitch, roll]: Point) -> Point {
    let (sy, cy) = yaw.sin_cos();
    let (sx, cx) = pitch.sin_cos();
    let (sz, cz) = roll.sin_cos();
    let a = x * cy + z * sy;
    let b = z * cy - x * sy;
    let c = y * cx - b * sx;
    [a * cz - c * sz, a * sz + c * cz, y * sx + b * cx]
}
fn project([x, y, z]: Point) -> Point {
    let perspective = 900.0 / (900.0 - z);
    [552.0 + x * perspective, 133.0 - y * perspective, z]
}
fn lighting(normal: Point, depth: f64) -> f64 {
    if normal[2] < 0.0 {
        return 0.30 + 0.10 * (1.0 + normal[2]);
    }
    let diffuse = (-0.45 * normal[0] + 0.65 * normal[1] + 0.61 * normal[2]).max(0.0);
    let reflection = (-0.25 * normal[0] + 0.36 * normal[1] + 0.9 * normal[2])
        .max(0.0)
        .powi(18);
    (0.65 + 0.20 * diffuse + 0.08 * ((depth + 60.0) / 120.0).clamp(0.0, 1.0) + 0.06 * reflection)
        .clamp(0.65, 1.0)
}
fn scene() -> &'static Scene {
    static SCENE: OnceLock<Scene> = OnceLock::new();
    SCENE.get_or_init(|| {
        // Same schematic shape as the Canvas banner, sampled for a terminal's dot grid.
        let protein: Vec<_> = (0..48 * 30)
            .map(|i| {
                let row = i / 30;
                let column = i % 30;
                let y = 38.0 + row as f64 * 190.0 / 47.0;
                let center = 10.0 * ((y - 28.0) * std::f64::consts::TAU / 140.0).cos();
                let radius = 51.0
                    - 28.0 * (-((y - 106.0) / 15.0).powi(2)).exp()
                    - 28.0 * (-((y - 202.0) / 15.0).powi(2)).exp();
                let angle = column as f64 * std::f64::consts::TAU / 30.0 + (y - 38.0) * 0.024;
                let p = [
                    center + radius * angle.cos(),
                    133.0 - y,
                    radius * angle.sin() * 0.75,
                ];
                let distance = (0..3)
                    .map(|i| (p[i] - ANCHOR[i]).powi(2))
                    .sum::<f64>()
                    .sqrt();
                let center_slope = -10.0 * std::f64::consts::TAU / 140.0
                    * ((y - 28.0) * std::f64::consts::TAU / 140.0).sin();
                let radius_slope = 56.0 / 225.0
                    * ((y - 106.0) * (-((y - 106.0) / 15.0).powi(2)).exp()
                        + (y - 202.0) * (-((y - 202.0) / 15.0).powi(2)).exp());
                let normal = [
                    0.75 * angle.cos(),
                    0.75 * (center_slope * angle.cos() + radius_slope),
                    angle.sin(),
                ];
                let length = normal.iter().map(|v| v * v).sum::<f64>().sqrt();
                (
                    p,
                    1.0 - smooth((distance - 24.0) / 36.0),
                    normal.map(|v| v / length),
                )
            })
            .collect();
        let mut atoms = Vec::new();
        let mut bonds = Vec::new();
        for ring in 0..2 {
            for i in 0..6 {
                let a = i as f64 * std::f64::consts::TAU / 6.0;
                atoms.push([
                    a.cos() * 14.5 + if ring == 1 { 18.5 } else { -18.5 },
                    a.sin() * 14.5,
                    (a * 2.0 + ring as f64).sin() * 5.0,
                ]);
                bonds.push((ring * 6 + i, ring * 6 + (i + 1) % 6));
            }
        }
        atoms.extend([
            [-50.0, 10.0, 0.0],
            [53.0, 2.0, 0.0],
            [64.0, -5.0, 0.0],
            [-57.0, 28.0, 0.0],
        ]);
        bonds.extend([(0, 9), (3, 12), (6, 13), (13, 14), (12, 15)]);
        let contacts = [2, 7, 12]
            .into_iter()
            .map(|atom| {
                let distance = |p: Point| {
                    (0..3)
                        .map(|i| (p[i] - atoms[atom][i] * 0.78 - ANCHOR[i]).powi(2))
                        .sum::<f64>()
                };
                let index = protein
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| distance(a.0).total_cmp(&distance(b.0)))
                    .unwrap()
                    .0;
                (atom, index)
            })
            .collect();
        Scene {
            protein,
            atoms,
            bonds,
            contacts,
        }
    })
}
struct Pose {
    state: State,
    angle: f64,
    anchor: Point,
    protein: Vec<Point>,
    ligand: Vec<Point>,
    normals: Vec<Point>,
}
fn pose(elapsed: f64) -> Pose {
    let scene = scene();
    let state = state(elapsed);
    let angle = elapsed * 0.22;
    let angles = [
        0.30 * angle.sin(),
        0.07 * (angle + 0.4).sin(),
        0.02 * angle.sin(),
    ];
    let free = [
        0.20 + 0.12 * angle.sin(),
        0.08 * angle.sin(),
        0.38 + 0.08 * angle.sin(),
    ];
    let ligand_angles = std::array::from_fn(|i| mix(free[i], angles[i], state.travel));
    let anchor = rotate(ANCHOR, angles);
    let center = [
        mix(295.0, -167.0 + anchor[0], state.travel),
        mix(9.0 + 2.0 * angle.sin(), anchor[1], state.travel),
        mix(0.0, anchor[2], state.travel),
    ];
    let protein: Vec<_> = scene
        .protein
        .iter()
        .map(|(p, _, _)| {
            let r = rotate(*p, angles);
            project([r[0] - 167.0, r[1], r[2]])
        })
        .collect();
    let ligand: Vec<_> = scene
        .atoms
        .iter()
        .map(|p| {
            let r = rotate(*p, ligand_angles);
            project(std::array::from_fn(|i| {
                r[i] * (1.0 - 0.22 * state.travel) + center[i]
            }))
        })
        .collect();
    let normals: Vec<_> = scene
        .protein
        .iter()
        .map(|(_, _, normal)| rotate(*normal, angles))
        .collect();
    Pose {
        state,
        angle,
        anchor,
        protein,
        ligand,
        normals,
    }
}
pub fn render_pixels(image: &mut crate::raster::Raster, elapsed: f64) {
    let scene = scene();
    let Pose {
        state,
        angle,
        anchor,
        protein,
        ligand,
        normals,
    } = pose(elapsed);
    image.clear();
    let gold = [250, 201, 116];
    let border = [51, 61, 72];
    for (a, b) in [
        ([4.5, 17.5, 200.0], [18.5, 17.5, 200.0]),
        ([168.5, 17.5, 200.0], [1099.5, 17.5, 200.0]),
        ([4.5, 17.5, 200.0], [4.5, 246.5, 200.0]),
        ([1099.5, 17.5, 200.0], [1099.5, 246.5, 200.0]),
        ([4.5, 246.5, 200.0], [18.5, 246.5, 200.0]),
        ([324.5, 246.5, 200.0], [988.5, 246.5, 200.0]),
        ([1064.5, 246.5, 200.0], [1099.5, 246.5, 200.0]),
    ] {
        image.line(a, b, 0.5, border, 1.0);
    }
    for x in [26.0, 1071.0] {
        for y in [67.0, 217.0] {
            image.line(
                [x - 3.0, y, 200.0],
                [x + 3.0, y, 200.0],
                0.25,
                [52, 75, 84],
                0.8,
            );
            image.line(
                [x, y - 3.0, 200.0],
                [x, y + 3.0, 200.0],
                0.25,
                [52, 75, 84],
                0.8,
            );
        }
    }
    for i in 0..26 {
        image.dot(
            [
                500.0 + i as f64 * 10.0,
                125.0 + (i as f64 * 0.28 + angle).sin() * 3.0,
                -100.0,
            ],
            0.35,
            [45, 80, 77],
            0.6,
        );
    }
    let mut order: Vec<_> = (0..protein.len()).collect();
    order.sort_unstable_by(|a, b| protein[*a][2].total_cmp(&protein[*b][2]));
    for i in order {
        let p = protein[i];
        let normal = normals[i];
        let depth = ((p[2] + 50.0) / 100.0).clamp(0.0, 1.0);
        let tint = scene.protein[i].1 * state.contact;
        let brightness = lighting(normal, p[2]);
        let color = std::array::from_fn(|channel| {
            mix(
                crate::raster::BACK[channel] as f64,
                mix(TEAL[channel], [250.0, 201.0, 116.0][channel], tint),
                brightness,
            ) as u8
        });
        image.dot(
            p,
            0.58 + 0.48 * depth,
            color,
            if normal[2] < 0.0 { 0.7 } else { 1.0 },
        );
    }
    if state.contact > 0.001 {
        for &(atom, point) in &scene.contacts {
            let (a, b) = (ligand[atom], protein[point]);
            for step in (0..12).step_by(2) {
                let start = std::array::from_fn(|i| mix(a[i], b[i], step as f64 / 12.0));
                let end = std::array::from_fn(|i| mix(a[i], b[i], (step + 1) as f64 / 12.0));
                image.line(start, end, 0.35, gold, state.contact * 0.7);
            }
        }
    }
    for &(a, b) in &scene.bonds {
        image.line(ligand[a], ligand[b], 0.38, [192, 156, 95], 1.0);
    }
    for (i, &p) in ligand.iter().enumerate() {
        let depth = ((p[2] + 40.0) / 100.0).clamp(0.0, 1.0);
        image.dot(
            p,
            1.25 + 0.35 * depth,
            if i == 15 { [99, 222, 195] } else { gold },
            1.0,
        );
        image.dot(
            [p[0] - 0.35, p[1] - 0.4, p[2] + 0.1],
            0.45,
            [255, 222, 155],
            0.35,
        );
    }
    if state.pulse > 0.001 {
        image.glow(
            project([anchor[0] - 167.0, anchor[1], anchor[2]]),
            state.pulse,
        );
    }
    // Frame gaps keep the caption integrated with the terminal background.
    image.text(24, 5, "MOLECULAR BINDING", gold);
    image.text(26, 31, "PROTEIN", [89, 226, 206]);
    image.text(808, 31, "MOLECULE", gold);
    image.text(
        26,
        240,
        "PROTEIN + MOLECULE / LIVE SIMULATION",
        [131, 151, 165],
    );
    image.text(1000, 240, "LIVE 3D", [99, 124, 135]);
    image.text(
        700,
        201,
        match state.label {
            "EXPLORING" => "IDLE / ROTATING",
            "APPROACH" => "APPROACH / POCKET SEARCH",
            "BOUND" => "BOUND / CONTACT PULSE",
            _ => "RELEASE / RETURN",
        },
        if state.contact > 0.5 {
            gold
        } else {
            [99, 124, 135]
        },
    );
}
pub fn render(area: Rect, buffer: &mut Buffer, elapsed: f64) {
    if area.width < 40 || area.height < 7 {
        return;
    }
    let scene = scene();
    let Pose {
        state,
        angle,
        anchor,
        protein,
        ligand,
        normals,
    } = pose(elapsed);
    let mut order: Vec<_> = (0..protein.len()).collect();
    order.sort_unstable_by(|a, b| protein[*a][2].total_cmp(&protein[*b][2]));
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Rgb(54, 65, 82)))
        .style(Style::default().bg(BACK))
        .title(Line::styled(
            "─ MOLECULAR BINDING ",
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        ))
        .title_bottom(Line::styled(
            format!("─ PROTEIN + MOLECULE / {} / LIVE 3D ", state.label),
            Color::Rgb(147, 159, 178),
        ));
    let inner = block.inner(area);
    let span = (inner.width as f64 / (2.0 * inner.height as f64) * 224.0).max(640.0);
    let left = 615.0 - span / 2.0;
    let vertical = span * inner.height as f64 / inner.width as f64;
    Canvas::default()
        .block(block)
        .background_color(BACK)
        .x_bounds([left, left + span])
        .y_bounds([H - 133.0 - vertical, H - 133.0 + vertical])
        .paint(|context| {
            if area.width >= 80 {
                context.print(
                    left + 12.0,
                    H - 42.0,
                    ratatui::text::Span::styled("PROTEIN", Color::Rgb(89, 226, 206)),
                );
                context.print(
                    808.0,
                    H - 42.0,
                    ratatui::text::Span::styled("MOLECULE", GOLD),
                );
                let label = match state.label {
                    "EXPLORING" => "IDLE / ROTATING",
                    "APPROACH" => "APPROACH / POCKET SEARCH",
                    "BOUND" => "BOUND / CONTACT PULSE",
                    _ => "RELEASE / RETURN",
                };
                context.print(
                    700.0,
                    H - 212.0,
                    ratatui::text::Span::styled(label, Color::Rgb(99, 124, 135)),
                );
            }
            for i in 0..26 {
                context.draw(&Points {
                    coords: &[(
                        500.0 + i as f64 * 10.0,
                        H - 125.0 - (i as f64 * 0.28 + angle).sin() * 3.0,
                    )],
                    color: Color::Rgb(34, 50, 52),
                });
            }
            // Keep rear dots dim and let front cells occlude them instead of merging both faces.
            for front in [false, true] {
                for &i in &order {
                    let normal = normals[i];
                    if (normal[2] >= 0.0) != front {
                        continue;
                    }
                    if !front && i % 3 != 0 {
                        continue;
                    }
                    let p = protein[i];
                    let gold = scene.protein[i].1 * state.contact;
                    let brightness = lighting(normal, p[2]);
                    let rgb: [u8; 3] = std::array::from_fn(|channel| {
                        let base = mix(TEAL[channel], [250.0, 201.0, 116.0][channel], gold);
                        mix([18.0, 23.0, 32.0][channel], base, brightness) as u8
                    });
                    context.draw(&Points {
                        coords: &[(p[0], H - p[1])],
                        color: Color::Rgb(rgb[0], rgb[1], rgb[2]),
                    });
                }
                context.layer();
            }
            if state.contact > 0.05 {
                for &(a, b) in &scene.contacts {
                    let (a, b) = (ligand[a], protein[b]);
                    for step in (0..8).step_by(2) {
                        let t = step as f64 / 8.0;
                        let end = (step + 1) as f64 / 8.0;
                        context.draw(&Bond {
                            x1: mix(a[0], b[0], t),
                            y1: H - mix(a[1], b[1], t),
                            x2: mix(a[0], b[0], end),
                            y2: H - mix(a[1], b[1], end),
                            color: GOLD,
                        });
                    }
                }
            }
            for &(a, b) in &scene.bonds {
                let (a, b) = (ligand[a], ligand[b]);
                context.draw(&Bond {
                    x1: a[0],
                    y1: H - a[1],
                    x2: b[0],
                    y2: H - b[1],
                    color: Color::Rgb(192, 156, 95),
                });
            }
            for (index, p) in ligand.iter().enumerate() {
                context.draw(&Circle {
                    x: p[0],
                    y: H - p[1],
                    radius: 2.5,
                    color: if index == 15 {
                        Color::Rgb(99, 222, 195)
                    } else {
                        GOLD
                    },
                });
            }
            if state.pulse > 0.02 {
                let p = project([anchor[0] - 167.0, anchor[1], anchor[2]]);
                context.draw(&Circle {
                    x: p[0],
                    y: H - p[1],
                    radius: 8.0 + state.pulse * 13.0,
                    color: Color::Rgb(
                        (100.0 + 150.0 * state.pulse) as u8,
                        (85.0 + 115.0 * state.pulse) as u8,
                        85,
                    ),
                });
            }
        })
        .render(area, buffer);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_teal_stays_visible_and_border_and_gold_keep_their_palette() {
        let mut image = crate::raster::Raster::new();
        render_pixels(&mut image, 0.0);
        let mut greens = Vec::new();
        for y in 38..230 {
            for x in 300..460 {
                let pixel = &image.pixels[(y * crate::raster::WIDTH + x) * 3..][..3];
                if pixel[1] > 65 && pixel[1] as u16 > pixel[0] as u16 * 3 / 2 && pixel[2] > pixel[0]
                {
                    greens.push(pixel[1]);
                }
            }
        }
        greens.sort_unstable();
        assert!(greens.len() > 2000);
        assert!(
            greens[greens.len() * 9 / 10] >= 165,
            "teal cores must not disappear into the dark background"
        );
        let border = &image.pixels[(17 * crate::raster::WIDTH + 500) * 3..][..3];
        assert!(border
            .iter()
            .zip([51, 61, 72])
            .all(|(&actual, expected)| actual.abs_diff(expected) <= 4));
        assert!(image.pixels.as_chunks::<3>().0.contains(&[250, 201, 116]));
    }
    #[test]
    fn live_pixels_keep_detail_and_continue_beyond_the_binding_cycle() {
        let mut image = crate::raster::Raster::new();
        render_pixels(&mut image, 0.12345);
        let first = image.pixels.clone();
        let colors: std::collections::HashSet<_> = first.as_chunks::<3>().0.iter().collect();
        assert!(
            colors.len() > 200,
            "pixel lighting and antialiasing must retain fine shades"
        );
        render_pixels(&mut image, 0.14012);
        let subframe_changes = first
            .iter()
            .zip(&image.pixels)
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            subframe_changes > 100,
            "motion must be calculated between recorded-frame timestamps"
        );
        assert!(
            subframe_changes < first.len() / 10,
            "nearby times must move smoothly"
        );
        render_pixels(&mut image, 8.12345);
        assert_ne!(
            first, image.pixels,
            "rotation must continue instead of rewinding every eight seconds"
        );
        let gold_in_pocket = |pixels: &[u8]| {
            (75..180)
                .flat_map(|y| (400..550).map(move |x| (y * crate::raster::WIDTH + x) * 3))
                .filter(|&i| {
                    pixels[i] > 130 && pixels[i] > pixels[i + 1] && pixels[i + 1] > pixels[i + 2]
                })
                .count()
        };
        let free = gold_in_pocket(&first);
        render_pixels(&mut image, 4.3);
        assert!(
            gold_in_pocket(&image.pixels) > free + 20,
            "binding must bring gold atoms and contacts into the pocket"
        );
    }
    #[test]
    fn surface_lighting_and_perspective_expose_depth() {
        assert!(lighting([-0.6, 0.0, 0.8], 30.0) > lighting([0.6, 0.0, 0.8], 30.0) + 0.08);
        assert!(lighting([0.0, 0.0, 1.0], 30.0) > lighting([0.0, 0.0, -1.0], -30.0) * 2.5);
        assert!(project([20.0, 0.0, 60.0])[0] > project([20.0, 0.0, -60.0])[0]);
        for (_, _, normal) in &scene().protein {
            assert!((normal.iter().map(|v| v * v).sum::<f64>() - 1.0).abs() < 1e-10);
        }
    }
    #[test]
    fn ligand_bonds_remain_connected_after_drawing_atoms() {
        use std::collections::HashSet;
        let dots = [
            (0, 0),
            (0, 1),
            (0, 2),
            (1, 0),
            (1, 1),
            (1, 2),
            (0, 3),
            (1, 3),
        ];
        for width in [72, 122] {
            let mut buffer = Buffer::empty(Rect::new(0, 0, width, 15));
            render(buffer.area, &mut buffer, 0.0);
            let mut pixels = HashSet::new();
            for y in 1..14 {
                for x in width * 3 / 5..width - 1 {
                    let cell = &buffer[(x, y)];
                    let Color::Rgb(r, g, b) = cell.fg else {
                        continue;
                    };
                    if r <= g || g <= b || r < 140 {
                        continue;
                    }
                    let code = cell.symbol().chars().next().unwrap() as u32;
                    if !(0x2800..=0x28ff).contains(&code) {
                        continue;
                    }
                    for (bit, (dx, dy)) in dots.iter().enumerate() {
                        if (code - 0x2800) & (1 << bit) != 0 {
                            pixels.insert((x as i32 * 2 + dx, y as i32 * 4 + dy));
                        }
                    }
                }
            }
            let total = pixels.len();
            let mut largest = 0;
            while let Some(&start) = pixels.iter().next() {
                let mut pending = vec![start];
                let mut count = 0;
                pixels.remove(&start);
                while let Some((x, y)) = pending.pop() {
                    count += 1;
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            if pixels.remove(&(x + dx, y + dy)) {
                                pending.push((x + dx, y + dy));
                            }
                        }
                    }
                }
                largest = largest.max(count);
            }
            assert!(total > 20);
            assert!(
                largest * 100 / total >= 85,
                "{width} columns: {largest}/{total} connected ligand dots"
            );
        }
    }
    #[test]
    fn binding_loop_and_schematic_geometry() {
        assert_eq!(state(0.0), state(8.0));
        assert_eq!(state(0.0).travel, 0.0);
        assert_eq!(state(4.3).travel, 1.0);
        assert_eq!(state(4.3).contact, 1.0);
        assert_eq!(state(6.0).label, "RELEASE");
        assert!(state(4.12).pulse > 0.9);
        assert_eq!(scene().protein.len(), 1440);
        let width = scene()
            .protein
            .iter()
            .map(|(p, _, _)| p[0])
            .fold(f64::NEG_INFINITY, f64::max)
            - scene()
                .protein
                .iter()
                .map(|(p, _, _)| p[0])
                .fold(f64::INFINITY, f64::min);
        assert!((100.0..140.0).contains(&width));
        assert!(190.0 > width * 1.5);
        assert_eq!(scene().atoms.len(), 16);
        for &(a, b) in &scene().bonds {
            assert!(a < 16 && b < 16);
        }
    }
    #[test]
    fn animation_is_bounded_responsive_and_moves() {
        for (width, height) in [(40, 7), (80, 10), (120, 14), (200, 18)] {
            let screen = Rect::new(0, 0, width + 4, height + 4);
            let area = Rect::new(2, 2, width, height);
            let mut first = Buffer::empty(screen);
            let mut next = Buffer::empty(screen);
            render(area, &mut first, 0.0);
            render(area, &mut next, 4.12);
            assert_ne!(first.content, next.content);
            for y in 0..screen.height {
                for x in 0..screen.width {
                    if !area.contains((x, y).into()) {
                        assert_eq!(first[(x, y)].symbol(), " ");
                    }
                }
            }
        }
        let mut small = Buffer::empty(Rect::new(0, 0, 39, 6));
        let before = small.clone();
        render(small.area, &mut small, 5.0);
        assert_eq!(small, before);
    }
}
