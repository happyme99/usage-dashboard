use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        canvas::{Canvas, Circle, Line as Bond, Points},
        Block, BorderType, Borders, Widget,
    },
};
use serde::Deserialize;
use std::sync::OnceLock;

type Point = [f64; 3];
const SURFACE: Color = Color::Rgb(22, 28, 38);
const EDGE: Color = Color::Rgb(54, 65, 82);
const MUTED: Color = Color::Rgb(147, 159, 178);
const GOLD: Color = Color::Rgb(255, 208, 130);

#[derive(Deserialize)]
struct Structure {
    backbone: Vec<[f64; 4]>,
    links: Vec<[usize; 2]>,
    ligand: Vec<[f64; 4]>,
    bonds: Vec<[usize; 2]>,
}
struct Model {
    structure: Structure,
    ribbon: Vec<(Point, usize)>,
    center: Point,
    radius: f64,
    ligand_center: Point,
    ligand_radius: f64,
}
fn bounds(points: &[[f64; 4]]) -> (Point, f64) {
    let center = std::array::from_fn(|axis| {
        points.iter().map(|p| p[axis]).sum::<f64>() / points.len() as f64
    });
    let radius = points
        .iter()
        .map(|p| {
            (0..3)
                .map(|i| (p[i] - center[i]).powi(2))
                .sum::<f64>()
                .sqrt()
        })
        .fold(0.0, f64::max);
    (center, radius)
}
fn model() -> &'static Model {
    static MODEL: OnceLock<Model> = OnceLock::new();
    MODEL.get_or_init(|| {
        let structure: Structure = serde_json::from_str(include_str!("../assets/2ity.json"))
            .expect("bundled 2ITY coordinates");
        let (center, radius) = bounds(&structure.backbone);
        let (ligand_center, ligand_radius) = bounds(&structure.ligand);
        let mut ribbon = Vec::new();
        for &[a, b] in &structure.links {
            let indices = [
                a.saturating_sub(1),
                a,
                b,
                (b + 1).min(structure.backbone.len() - 1),
            ];
            let p = indices.map(|i| structure.backbone[i]);
            // Smooth the C-alpha trace into a narrow ribbon; keep gaps unconnected.
            for step in 0..6 {
                let t = step as f64 / 6.0;
                let point: Point = std::array::from_fn(|i| {
                    0.5 * (2.0 * p[1][i]
                        + (-p[0][i] + p[2][i]) * t
                        + (2.0 * p[0][i] - 5.0 * p[1][i] + 4.0 * p[2][i] - p[3][i]) * t * t
                        + (-p[0][i] + 3.0 * p[1][i] - 3.0 * p[2][i] + p[3][i]) * t * t * t)
                });
                let tangent: Point = std::array::from_fn(|i| p[2][i] - p[0][i]);
                let bend: Point = std::array::from_fn(|i| p[3][i] - p[1][i]);
                let normal = [
                    tangent[1] * bend[2] - tangent[2] * bend[1],
                    tangent[2] * bend[0] - tangent[0] * bend[2],
                    tangent[0] * bend[1] - tangent[1] * bend[0],
                ];
                let length = normal.iter().map(|v| v * v).sum::<f64>().sqrt().max(0.001);
                let kind = structure.backbone[a][3] as usize;
                let width = [0.25, 1.1, 1.5][kind];
                for band in -2..=2 {
                    ribbon.push((
                        std::array::from_fn(|i| {
                            point[i] + normal[i] / length * width * band as f64 / 2.0
                        }),
                        kind,
                    ));
                }
            }
        }
        Model {
            structure,
            ribbon,
            center,
            radius,
            ligand_center,
            ligand_radius,
        }
    })
}
fn project(point: Point, center: Point, radius: f64, elapsed: f64) -> Point {
    let [x, y, z] = std::array::from_fn(|i| (point[i] - center[i]) / radius);
    let yaw = elapsed * 0.16 + 0.8;
    let pitch = -0.4 + (elapsed * 0.07).sin() * 0.2;
    let x1 = x * yaw.cos() + z * yaw.sin();
    let z1 = z * yaw.cos() - x * yaw.sin();
    let y1 = y * pitch.cos() - z1 * pitch.sin();
    let depth = z1 * pitch.cos() + y * pitch.sin();
    let perspective = 1.0 / (1.0 - depth * 0.15);
    [x1 * perspective, y1 * perspective, depth]
}
fn shade(rgb: [u8; 3], depth: f64) -> Color {
    let light = (0.65 + depth * 0.4).clamp(0.3, 1.0);
    let [r, g, b] = rgb.map(|value| (value as f64 * light) as u8);
    Color::Rgb(r, g, b)
}
fn atom_color(element: usize) -> Color {
    match element {
        1 => Color::Rgb(150, 178, 255),
        2 => Color::Rgb(255, 133, 153),
        3 => Color::Rgb(137, 226, 174),
        _ => GOLD,
    }
}
pub fn render(area: Rect, buffer: &mut Buffer, elapsed: f64) {
    if area.width < 40 || area.height < 7 {
        return;
    }
    let model = model();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(EDGE))
        .style(Style::default().bg(SURFACE))
        .title(Line::styled(
            "─ MOLECULAR ATLAS ",
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        ))
        .title_bottom(Line::styled("─ EGFR + gefitinib · PDB 2ITY ", MUTED));
    let inner = block.inner(area);
    let width = inner.width as f64;
    let height = inner.height as f64;
    let expanded = area.width >= 76;
    let center_x = width * if expanded { 0.32 } else { 0.5 };
    let scale = (height * 0.95).min(width * if expanded { 0.25 } else { 0.4 });
    let mut protein: Vec<_> = model
        .ribbon
        .iter()
        .map(|&(p, kind)| (project(p, model.center, model.radius, elapsed), kind))
        .collect();
    protein.sort_unstable_by(|a, b| a.0[2].total_cmp(&b.0[2]));
    let ligand: Vec<_> = model
        .structure
        .ligand
        .iter()
        .map(|p| project([p[0], p[1], p[2]], model.center, model.radius, elapsed))
        .collect();
    Canvas::default()
        .block(block)
        .background_color(SURFACE)
        .x_bounds([0.0, width])
        .y_bounds([-height, height])
        .paint(|context| {
            for &(p, kind) in &protein {
                let color = shade(
                    [[78, 130, 159], [107, 224, 202], [170, 162, 235]][kind],
                    p[2],
                );
                context.draw(&Points {
                    coords: &[(center_x + p[0] * scale, p[1] * scale)],
                    color,
                });
            }
            context.layer();
            for &[a, b] in &model.structure.bonds {
                let (a, b) = (ligand[a], ligand[b]);
                context.draw(&Bond {
                    x1: center_x + a[0] * scale,
                    y1: a[1] * scale,
                    x2: center_x + b[0] * scale,
                    y2: b[1] * scale,
                    color: GOLD,
                });
            }
            if expanded {
                let inset_x = width * 0.79;
                let inset_scale = (height * 0.65).min(width * 0.16);
                let closeup: Vec<_> = model
                    .structure
                    .ligand
                    .iter()
                    .map(|p| {
                        project(
                            [p[0], p[1], p[2]],
                            model.ligand_center,
                            model.ligand_radius,
                            elapsed * 1.5,
                        )
                    })
                    .collect();
                context.print(
                    3.0,
                    height - 1.5,
                    Span::styled("EGFR", Style::default().fg(Color::Rgb(107, 224, 202))),
                );
                context.print(
                    width * 0.65,
                    height - 1.5,
                    Span::styled("GEFITINIB", Style::default().fg(GOLD)),
                );
                for &[a, b] in &model.structure.bonds {
                    let (a, b) = (closeup[a], closeup[b]);
                    context.draw(&Bond {
                        x1: inset_x + a[0] * inset_scale,
                        y1: a[1] * inset_scale - 0.5,
                        x2: inset_x + b[0] * inset_scale,
                        y2: b[1] * inset_scale - 0.5,
                        color: GOLD,
                    });
                }
                context.layer();
                for (i, p) in closeup.iter().enumerate() {
                    context.draw(&Circle {
                        x: inset_x + p[0] * inset_scale,
                        y: p[1] * inset_scale - 0.5,
                        radius: 0.35,
                        color: atom_color(model.structure.ligand[i][3] as usize),
                    });
                }
            }
        })
        .render(area, buffer);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_structure_and_projection_are_valid() {
        let model = model();
        assert_eq!(model.structure.backbone.len(), 300);
        assert_eq!(model.structure.ligand.len(), 31);
        assert_eq!(model.structure.bonds.len(), 34);
        for &[a, b] in &model.structure.bonds {
            assert!(a < 31 && b < 31 && a != b);
        }
        for &(p, kind) in &model.ribbon {
            assert!(kind < 3);
            assert!(project(p, model.center, model.radius, 42.0)
                .iter()
                .all(|v| v.is_finite()));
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
            render(area, &mut next, 5.0);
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
