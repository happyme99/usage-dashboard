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
const W: f64 = 1104.0;
const H: f64 = 258.0;
const ANCHOR: Point = [104.0, -3.0, 12.0];
const BACK: Color = Color::Rgb(22, 28, 38);
const GOLD: Color = Color::Rgb(250, 207, 131);
struct Scene {
    protein: Vec<(Point, f64)>,
    atoms: Vec<Point>,
    bonds: Vec<(usize, usize)>,
    contacts: Vec<(usize, usize)>,
}
#[derive(Debug, PartialEq)]
struct State {
    phase: f64,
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
    let travel = if phase < 0.15 {
        0.0
    } else if phase < 0.43 {
        ease((phase - 0.15) / 0.28)
    } else if phase < 0.67 {
        1.0
    } else if phase < 0.94 {
        1.0 - ease((phase - 0.67) / 0.27)
    } else {
        0.0
    };
    let contact = smooth((phase - 0.43) / 0.055) * (1.0 - smooth((phase - 0.67) / 0.065));
    let pulse = contact
        * ((-((phase - 0.515) / 0.021).powi(2)).exp()
            + 0.68 * (-((phase - 0.60) / 0.024).powi(2)).exp());
    let label = if !(0.15..0.94).contains(&phase) {
        "EXPLORING"
    } else if phase < 0.43 {
        "APPROACH"
    } else if phase < 0.67 {
        "BOUND"
    } else {
        "RELEASE"
    };
    State {
        phase,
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
    let p = 900.0 / (900.0 - z);
    [552.0 + x * p, 140.0 - y * p, z]
}
fn scene() -> &'static Scene {
    static SCENE: OnceLock<Scene> = OnceLock::new();
    SCENE.get_or_init(|| {
        // Same schematic shape as the Canvas banner, sampled for a terminal's dot grid.
        let protein: Vec<_> = (0..900)
            .map(|i| {
                let ny = 1.0 - 2.0 * (i as f64 + 0.5) / 900.0;
                let angle = i as f64 * std::f64::consts::PI * (3.0 - 5.0f64.sqrt());
                let radius = (1.0 - ny * ny).sqrt();
                let nx = angle.cos() * radius;
                let nz = angle.sin() * radius;
                let rough = 1.0
                    + 0.055 * (ny * 7.0 + nz * 3.0).sin() * (nx * 5.0).cos()
                    + 0.035 * (nz * 11.0 - nx * 4.0).sin();
                let (mut x, y, z) = (nx * 134.0 * rough, ny * 76.0 * rough, nz * 66.0 * rough);
                if x > 0.0 {
                    x -= 64.0 * (-(y / 27.0).powi(2) - (z / 33.0).powi(2)).exp() * nx * nx;
                }
                let distance =
                    ((x - ANCHOR[0]).powi(2) + (y - ANCHOR[1]).powi(2) + (z - ANCHOR[2]).powi(2))
                        .sqrt();
                ([x, y, z], 1.0 - smooth((distance - 23.0) / 39.0))
            })
            .collect();
        let mut atoms = Vec::new();
        let mut bonds = Vec::new();
        for ring in 0..2 {
            for i in 0..6 {
                let a = i as f64 * std::f64::consts::TAU / 6.0;
                atoms.push([
                    a.cos() * 18.0 + if ring == 1 { 23.0 } else { -23.0 },
                    a.sin() * 18.0,
                    (a * 2.0 + ring as f64).sin() * 5.0,
                ]);
                bonds.push((ring * 6 + i, ring * 6 + (i + 1) % 6));
            }
        }
        atoms.extend([[-51.0, 12.0, 5.0], [51.0, -12.0, -2.0], [62.0, 0.0, 3.0]]);
        bonds.extend([(0, 9), (3, 12), (6, 13), (13, 14)]);
        let contacts = [2, 7, 12]
            .into_iter()
            .map(|atom| {
                let distance = |p: Point| {
                    (0..3)
                        .map(|i| (p[i] - atoms[atom][i] - ANCHOR[i]).powi(2))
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
pub fn render(area: Rect, buffer: &mut Buffer, elapsed: f64) {
    if area.width < 40 || area.height < 7 {
        return;
    }
    let scene = scene();
    let state = state(elapsed);
    let angle = state.phase * std::f64::consts::TAU;
    let angles = [
        0.14 + 0.16 * angle.sin(),
        -0.10 + 0.065 * angle.cos(),
        -0.05 + 0.045 * angle.sin(),
    ];
    let free = [
        0.40 + 0.24 * (angle + 0.5).sin(),
        0.15 + 0.15 * (angle - 0.6).cos(),
        -0.18 + 0.12 * (angle * 2.0).sin(),
    ];
    let ligand_angles = std::array::from_fn(|i| mix(free[i], angles[i], state.travel));
    let anchor = rotate(ANCHOR, angles);
    let center = [
        mix(285.0, -215.0 + anchor[0], state.travel),
        mix(3.0 * angle.sin(), anchor[1], state.travel),
        mix(0.0, anchor[2], state.travel),
    ];
    let protein: Vec<_> = scene
        .protein
        .iter()
        .map(|(p, _)| {
            let r = rotate(*p, angles);
            project([r[0] - 215.0, r[1], r[2]])
        })
        .collect();
    let ligand: Vec<_> = scene
        .atoms
        .iter()
        .map(|p| {
            let r = rotate(*p, ligand_angles);
            project(std::array::from_fn(|i| r[i] + center[i]))
        })
        .collect();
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
            format!("─ PROTEIN · {} · LIGAND ", state.label),
            Color::Rgb(147, 159, 178),
        ));
    Canvas::default()
        .block(block)
        .background_color(BACK)
        .x_bounds([0.0, W])
        .y_bounds([0.0, H])
        .paint(|context| {
            for &i in &order {
                let p = protein[i];
                let gold = scene.protein[i].1 * state.contact;
                let brightness = 0.25 + 0.7 * ((p[2] + 80.0) / 160.0).clamp(0.0, 1.0);
                let rgb: [u8; 3] = std::array::from_fn(|i| {
                    (mix([69.0, 207.0, 192.0][i], [246.0, 199.0, 116.0][i], gold) * brightness)
                        as u8
                });
                context.draw(&Points {
                    coords: &[(p[0], H - p[1])],
                    color: Color::Rgb(rgb[0], rgb[1], rgb[2]),
                });
            }
            context.layer();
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
                    color: Color::Rgb(190, 154, 98),
                });
            }
            context.layer();
            for p in &ligand {
                context.draw(&Circle {
                    x: p[0],
                    y: H - p[1],
                    radius: 3.5,
                    color: GOLD,
                });
            }
            if state.pulse > 0.02 {
                let p = project([anchor[0] - 215.0, anchor[1], anchor[2]]);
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
    fn binding_loop_and_schematic_geometry() {
        assert_eq!(state(0.0), state(8.0));
        assert_eq!(state(0.0).travel, 0.0);
        assert_eq!(state(4.3).travel, 1.0);
        assert_eq!(state(4.3).contact, 1.0);
        assert_eq!(state(6.0).label, "RELEASE");
        assert!(state(4.12).pulse > 0.9);
        assert_eq!(scene().protein.len(), 900);
        assert_eq!(scene().atoms.len(), 15);
        for &(a, b) in &scene().bonds {
            assert!(a < 15 && b < 15);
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
