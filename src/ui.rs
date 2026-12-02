use crate::data::{now, Provider, Quota};
use chrono::{FixedOffset, TimeZone};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph, Widget},
};
use serde_json::Value;

const TEXT: Color = Color::Rgb(228, 234, 243);
const MUTED: Color = Color::Rgb(147, 159, 178);
const EDGE: Color = Color::Rgb(54, 65, 82);
const BACK: Color = Color::Rgb(22, 28, 38);
const GPU: Color = Color::Rgb(103, 221, 193);
fn accent(index: usize) -> Color {
    if index == 0 {
        Color::Rgb(244, 167, 137)
    } else {
        Color::Rgb(168, 190, 255)
    }
}
fn bold(color: Color) -> Style {
    Style::default().fg(color).add_modifier(Modifier::BOLD)
}
pub fn kst(timestamp: f64, format: &str) -> String {
    FixedOffset::east_opt(9 * 3600)
        .unwrap()
        .timestamp_opt(timestamp as i64, 0)
        .single()
        .map(|t| t.format(format).to_string())
        .unwrap_or_else(|| "—".into())
}
fn tokens(value: u64) -> String {
    if value >= 1_000_000_000 {
        format!("{:.2}B", value as f64 / 1e9)
    } else if value >= 1_000_000 {
        format!("{:.2}M", value as f64 / 1e6)
    } else if value >= 1000 {
        format!("{:.1}K", value as f64 / 1e3)
    } else {
        value.to_string()
    }
}
fn pct(value: Option<f64>) -> String {
    value
        .filter(|n| n.is_finite())
        .map(|n| format!("{n:.1}%"))
        .unwrap_or_else(|| "—".into())
}
fn countdown(at: Option<f64>) -> String {
    let Some(at) = at else {
        return "Reset unknown".into();
    };
    let seconds = (at - now()).max(0.0) as u64;
    if seconds == 0 {
        "due".into()
    } else if seconds >= 86400 {
        format!("{}d {}h", seconds / 86400, seconds % 86400 / 3600)
    } else {
        format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60)
    }
}
fn meter(value: Option<f64>, width: usize, color: Color) -> Vec<Span<'static>> {
    let filled = (value.unwrap_or(0.0).clamp(0.0, 100.0) * width as f64 / 100.0).round() as usize;
    vec![
        Span::styled("━".repeat(filled), color),
        Span::styled("─".repeat(width - filled), EDGE),
    ]
}
fn provider(
    p: &Provider,
    width: u16,
    index: usize,
    window: usize,
    remaining: bool,
    compact: bool,
) -> Vec<Line<'static>> {
    let inner = width.saturating_sub(4) as usize;
    let mut lines = vec![Line::styled(
        format!("{} · {}", p.plan, p.active_model)
            .trim_matches([' ', '·'])
            .to_string(),
        MUTED,
    )];
    if !compact {
        lines.push(Line::default());
    }
    for quota in [&p.primary_quota, &p.secondary_quota]
        .into_iter()
        .filter_map(Option::as_ref)
        .chain(p.extra_quotas.iter())
    {
        let value = quota.used_percent.map(|used| {
            if remaining {
                (100.0 - used).max(0.0)
            } else {
                used
            }
        });
        let color = match quota.used_percent.unwrap_or(0.0) {
            n if n >= 90.0 => Color::Rgb(255, 130, 146),
            n if n >= 70.0 => Color::Rgb(255, 209, 132),
            _ => accent(index),
        };
        let label = if compact {
            quota.label.split_whitespace().next().unwrap_or("")
        } else {
            &quota.label
        };
        if compact {
            lines.push(Line::from(vec![
                Span::raw(format!("{label} ")),
                Span::styled(pct(value), bold(color)),
                Span::styled(
                    quota
                        .resets_at
                        .map(|at| format!(" · {} KST", kst(at, "%m/%d %H:%M")))
                        .unwrap_or_else(|| " · reset unknown".into()),
                    MUTED,
                ),
            ]));
        } else {
            if lines.len() > 2 {
                lines.push(Line::default());
            }
            lines.push(Line::from(vec![
                Span::raw(format!(
                    "{}{}",
                    label,
                    " ".repeat(inner.saturating_sub(label.len() + pct(value).len()))
                )),
                Span::styled(pct(value), bold(color)),
            ]));
            lines.push(Line::from(meter(value, inner, color)));
            lines.push(Line::styled(reset_line(quota), MUTED));
        }
    }
    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::styled(format!("{} tokens  ", ["5h", "24h", "7d"][window]), MUTED),
        Span::styled(tokens(p.bucket(window).total), bold(accent(index))),
        Span::styled(format!(" · {} turns", p.bucket(window).turns), MUTED),
    ]));
    lines
}
fn reset_line(q: &Quota) -> String {
    q.resets_at
        .map(|at| format!("{} KST · {}", kst(at, "%m/%d %H:%M"), countdown(Some(at))))
        .unwrap_or_else(|| "Reset time unavailable".into())
}
fn panel(
    title: Line<'static>,
    note: &str,
    lines: Vec<Line<'static>>,
    area: Rect,
    buffer: &mut Buffer,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(EDGE))
        .style(Style::default().fg(TEXT).bg(BACK))
        .title(title)
        .title_bottom(Line::styled(note.to_string(), MUTED))
        .padding(ratatui::widgets::Padding::horizontal(1));
    Paragraph::new(lines).block(block).render(area, buffer);
}
pub fn content(
    providers: &[Provider],
    gpu: &Value,
    error: &str,
    width: u16,
    window: usize,
    args: &crate::Args,
) -> Buffer {
    let (remaining, offline, interval, compact) =
        (args.remaining, args.offline, args.interval, args.compact);
    let paired = width >= 68 && !compact;
    let card_width = if paired {
        width.saturating_sub(2) / 2
    } else {
        width
    };
    let cards: Vec<_> = providers
        .iter()
        .enumerate()
        .map(|(i, p)| provider(p, card_width, i, window, remaining, compact))
        .collect();
    let height = cards.iter().map(|c| c.len() as u16 + 2).max().unwrap_or(5);
    let provider_height = if paired {
        height
    } else {
        cards.iter().map(|c| c.len() as u16 + 2).sum::<u16>() + 1
    };
    let gpus = gpu["gpus"].as_array();
    let gpu_height = gpus.map(|g| g.len() as u16 + 4).unwrap_or(4);
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, 2 + provider_height + 1 + gpu_height));
    let mode = if offline { "○ OFFLINE" } else { "● LIVE" };
    let header = Line::from(vec![
        Span::styled(" USAGE  ", bold(TEXT)),
        Span::styled(mode, GPU),
        Span::styled(
            format!(
                " · {} · Auto {interval}s · {}",
                if remaining { "LEFT" } else { "USED" },
                kst(now(), "%H:%M:%S KST")
            ),
            MUTED,
        ),
    ]);
    Paragraph::new(header).render(Rect::new(0, 0, width, 1), &mut buffer);
    let mut y = 2;
    for (i, (p, lines)) in providers.iter().zip(cards).enumerate() {
        let h = if paired {
            height
        } else {
            lines.len() as u16 + 2
        };
        let area = Rect::new(
            if paired {
                i as u16 * (card_width + 2)
            } else {
                0
            },
            y,
            card_width,
            h,
        );
        let note = if p.quota_note.is_empty() {
            if p.quota_source == "api" {
                "Usage API"
            } else {
                "Session logs"
            }
        } else {
            &p.quota_note
        };
        panel(
            Line::styled(format!(" {} ", p.name), bold(accent(i))),
            note,
            lines,
            area,
            &mut buffer,
        );
        if !paired {
            y += h + 1;
        }
    }
    y = 2 + provider_height + 1;
    let mut lines = vec![];
    let mut title = " GPUs ".to_string();
    if let Some(gpus) = gpus {
        title = format!(" GPUs · {} ", gpus.len());
        let wide = width >= 100;
        let owners = width >= 60;
        let bar_width = if wide {
            ((width as usize).saturating_sub(70) / 2).min(24)
        } else {
            ((width as usize).saturating_sub(52) / 2).clamp(3, 10)
        };
        let model = gpus
            .first()
            .and_then(|g| g["name"].as_str())
            .unwrap_or("NVIDIA");
        if gpus.iter().all(|g| g["name"] == model) && width >= 48 {
            title = format!(
                " GPUs · {} × {} ",
                gpus.len(),
                model.trim_start_matches("NVIDIA ")
            );
        }
        let load_width = if width >= 55 { bar_width } else { 0 } + 8;
        let memory_width = if width >= 66 { bar_width } else { 0 } + 13;
        let mut headings = format!(
            "{:<4}{:<load_width$}{:<memory_width$}{:>4}",
            "GPU", "Utilization", "VRAM · GiB", "Temp"
        );
        if wide {
            headings.push_str("  Power");
        }
        if owners {
            headings.push_str("   Users");
        }
        lines.push(Line::styled(headings, MUTED));
        lines.push(Line::styled(
            "─".repeat(width.saturating_sub(4) as usize),
            EDGE,
        ));
        for gpu in gpus {
            let used = gpu["memory.used"].as_f64();
            let total = gpu["memory.total"].as_f64();
            let memory = used
                .zip(total)
                .filter(|(_, t)| *t > 0.0)
                .map(|(u, t)| 100.0 * u / t);
            let mut spans = vec![Span::styled(
                format!("{:02}  ", gpu["index"].as_u64().unwrap_or(0)),
                bold(TEXT),
            )];
            if width >= 55 {
                spans.extend(meter(gpu["utilization.gpu"].as_f64(), bar_width, GPU));
            }
            spans.push(Span::raw(format!(
                " {:>4}   ",
                gpu["utilization.gpu"]
                    .as_u64()
                    .map(|n| format!("{n}%"))
                    .unwrap_or_else(|| "—".into())
            )));
            if width >= 66 {
                spans.extend(meter(
                    memory,
                    bar_width,
                    if memory.unwrap_or(0.0) >= 90.0 {
                        Color::Yellow
                    } else {
                        GPU
                    },
                ));
            }
            let memory_label = used
                .zip(total)
                .map(|(u, t)| format!("{:.1}/{:.1}", u / 1024.0, t / 1024.0))
                .unwrap_or_else(|| "—".into());
            spans.push(Span::raw(format!(" {:>9}   ", memory_label)));
            spans.push(Span::styled(
                format!(
                    "{:>4}",
                    gpu["temperature.gpu"]
                        .as_u64()
                        .map(|n| format!("{n}°C"))
                        .unwrap_or_else(|| "—".into())
                ),
                MUTED,
            ));
            if wide {
                spans.push(Span::styled(
                    format!(" {:>5}W", gpu["power.draw"].as_u64().unwrap_or(0)),
                    MUTED,
                ));
            }
            if owners {
                let users = gpu["users"]
                    .as_object()
                    .map(|users| {
                        users
                            .iter()
                            .map(|(name, count)| {
                                if count.as_u64().unwrap_or(0) > 1 {
                                    format!("{name}×{count}")
                                } else {
                                    name.clone()
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_else(|| "—".into());
                spans.push(Span::styled(
                    format!("   {}", if users.is_empty() { "idle" } else { &users }),
                    MUTED,
                ));
            }
            lines.push(Line::from(spans));
        }
    } else {
        lines.push(Line::styled(
            if error.is_empty() {
                "Reading GPUs…"
            } else {
                error
            }
            .to_string(),
            MUTED,
        ));
    }
    panel(
        Line::styled(title, bold(GPU)),
        "",
        lines,
        Rect::new(0, y, width, gpu_height),
        &mut buffer,
    );
    buffer
}
#[cfg(test)]
mod tests {
    #[test]
    fn narrow_and_docked_layouts_keep_quotas_and_gpu_values() {
        use crate::data::{Provider, Quota};
        use clap::Parser;
        use serde_json::json;
        let mut provider = Provider::new("claude");
        provider.primary_quota = Some(Quota {
            label: "5h Window".into(),
            used_percent: Some(42.0),
            resets_at: Some(1796235300.0),
            window_minutes: 300,
        });
        let gpu = json!({"gpus":[{"index":0,"name":"NVIDIA Test","memory.used":1024,
            "memory.total":2048,"utilization.gpu":42,"temperature.gpu":60,"users":{}}]});
        for width in [40, 55, 80, 120] {
            for compact in [false, true] {
                let mut args = crate::Args::parse_from(["usage"]);
                args.compact = compact;
                let buffer = super::content(&[provider.clone()], &gpu, "", width, 0, &args);
                let text = buffer
                    .content
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<String>();
                assert!(text.contains("42.0%"));
                assert!(text.contains("12/03 03:15 KST"));
                assert!(text.contains("1.0/2.0"));
            }
        }
    }
    #[test]
    fn kst_crosses_midnight() {
        assert_eq!(super::kst(1796235300.0, "%m/%d %H:%M"), "12/03 03:15");
    }
}
