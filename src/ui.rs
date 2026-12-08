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
pub const MUTED: Color = Color::Rgb(147, 159, 178);
const EDGE: Color = Color::Rgb(60, 72, 90);
pub const PANEL_RGB: [u8; 3] = [22, 28, 38];
pub const BACK: Color = Color::Rgb(PANEL_RGB[0], PANEL_RGB[1], PANEL_RGB[2]);
pub const GPU: Color = Color::Rgb(103, 221, 193);
fn accent(index: usize) -> Color {
    if index == 0 {
        Color::Rgb(244, 167, 137)
    } else {
        Color::Rgb(168, 190, 255)
    }
}
pub fn bold(color: Color) -> Style {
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
    } else if seconds >= 3600 {
        format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60)
    } else {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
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
    let padding = if width >= 50 { 2 } else { 1 };
    let inner = width.saturating_sub(2 + 2 * padding) as usize;
    let details = [p.plan.as_str(), p.active_model.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let mut lines = vec![Line::styled(
        if details.is_empty() {
            "No recent activity".into()
        } else {
            details
        },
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
        let label = &quota.label;
        if lines.len() > if compact { 1 } else { 2 } {
            lines.push(Line::default());
        }
        if compact {
            let bar_width = inner.saturating_sub(label.len() + pct(value).len() + 2);
            let mut spans = vec![Span::raw(format!("{label} "))];
            spans.extend(meter(value, bar_width, color));
            spans.push(Span::styled(format!(" {}", pct(value)), bold(color)));
            lines.push(Line::from(spans));
        } else {
            lines.push(Line::from(vec![
                Span::raw(format!(
                    "{}{}",
                    label,
                    " ".repeat(inner.saturating_sub(label.len() + pct(value).len()))
                )),
                Span::styled(pct(value), bold(color)),
            ]));
            lines.push(Line::from(meter(value, inner, color)));
        }
        lines.push(Line::styled(reset_line(quota), MUTED));
    }
    if !compact {
        lines.push(Line::default());
    }
    lines.push(Line::from(vec![
        Span::styled(format!("{} tokens  ", ["5h", "24h", "7d"][window]), MUTED),
        Span::styled(tokens(p.bucket(window).total), bold(accent(index))),
        Span::styled(format!("  ·  {} turns", p.bucket(window).turns), MUTED),
    ]));
    lines
}
fn reset_line(q: &Quota) -> String {
    q.resets_at
        .map(|at| {
            format!(
                "{} KST · {}",
                kst(at, "%m/%d (%a) %H:%M"),
                countdown(Some(at))
            )
        })
        .unwrap_or_else(|| "Reset time unavailable".into())
}
fn panel(
    title: Line<'static>,
    note: &str,
    lines: Vec<Line<'static>>,
    area: Rect,
    buffer: &mut Buffer,
    padding: u16,
) {
    let block = panel_block(title, note).padding(ratatui::widgets::Padding::horizontal(padding));
    Paragraph::new(lines).block(block).render(area, buffer);
}
pub fn panel_block(title: Line<'static>, note: &str) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(EDGE).bg(Color::Reset))
        .style(Style::default().fg(TEXT).bg(BACK))
        .title_style(Style::default().bg(BACK))
        .title(title)
        .title_bottom(Line::styled(
            if note.is_empty() {
                String::new()
            } else {
                format!(" {note} ")
            },
            MUTED,
        ))
}
pub fn content(
    providers: &[Provider],
    gpu: &Value,
    error: &str,
    width: u16,
    height_limit: u16,
    window: usize,
    args: &crate::Args,
) -> Buffer {
    let (remaining, offline, interval) = (args.remaining, args.offline, args.interval);
    let paired = width >= 68;
    let left_width = if paired {
        width.saturating_sub(2) / 2
    } else {
        width
    };
    let card_width = |index: usize| {
        if paired && index == 1 {
            width.saturating_sub(left_width + 2)
        } else {
            left_width
        }
    };
    let gpus = gpu["gpus"].as_array();
    let gpu_height = gpus.map(|g| g.len() as u16 + 4).unwrap_or(4);
    let mut cards: Vec<_> = providers
        .iter()
        .enumerate()
        .map(|(i, p)| provider(p, card_width(i), i, window, remaining, false))
        .collect();
    let natural = cards.iter().map(|c| c.len() as u16 + 2);
    let provider_height = if paired {
        natural.max().unwrap_or(5)
    } else {
        natural.sum::<u16>() + 1
    };
    if 3 + provider_height + gpu_height > height_limit {
        cards = providers
            .iter()
            .enumerate()
            .map(|(i, p)| provider(p, card_width(i), i, window, remaining, true))
            .collect();
    }
    let height = cards.iter().map(|c| c.len() as u16 + 2).max().unwrap_or(5);
    let provider_height = if paired {
        height
    } else {
        cards.iter().map(|c| c.len() as u16 + 2).sum::<u16>() + 1
    };
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, 2 + provider_height + 1 + gpu_height));
    let mut header = Line::from(vec![
        Span::styled(" USAGE", bold(TEXT)),
        Span::styled(
            if offline {
                "  ○ OFFLINE"
            } else {
                "  ● LIVE"
            },
            if offline { MUTED } else { GPU },
        ),
    ]);
    if width >= 68 {
        header.push_span(Span::styled(
            if remaining {
                "  ·  Quota left"
            } else {
                "  ·  Quota used"
            },
            MUTED,
        ));
    }
    let clock = format!("{} · Auto {interval}s", kst(now(), "%H:%M:%S KST"));
    header.push_span(Span::raw(" ".repeat(
        (width as usize).saturating_sub(header.width() + clock.len() + 1),
    )));
    header.push_span(Span::styled(clock, MUTED));
    Paragraph::new(header).render(Rect::new(0, 0, width, 1), &mut buffer);
    let mut y = 2;
    for (i, (p, mut lines)) in providers.iter().zip(cards).enumerate() {
        let h = if paired {
            height
        } else {
            lines.len() as u16 + 2
        };
        if paired {
            while lines.len() < height.saturating_sub(2) as usize {
                lines.insert(lines.len().saturating_sub(1), Line::default());
            }
        }
        let area = Rect::new(
            if paired {
                i as u16 * (left_width + 2)
            } else {
                0
            },
            y,
            card_width(i),
            h,
        );
        panel(
            Line::styled(format!("  {} ", p.name), bold(accent(i))),
            "",
            lines,
            area,
            &mut buffer,
            if card_width(i) >= 50 { 2 } else { 1 },
        );
        if !paired {
            y += h + 1;
        }
    }
    y = 2 + provider_height + 1;
    let mut lines = vec![];
    let mut title = "  GPUs ".to_string();
    if let Some(gpus) = gpus {
        title = format!("  GPUs  ·  {} ", gpus.len());
        let wide = width >= 100;
        let owners = width >= 72;
        let mut bar_width =
            ((width as usize).saturating_sub(if wide { 80 } else { 65 }) / 2).clamp(5, 24);
        let model = gpus
            .first()
            .and_then(|g| g["name"].as_str())
            .unwrap_or("NVIDIA");
        if gpus.iter().all(|g| g["name"] == model) && width >= 48 {
            title = format!(
                "  GPUs  ·  {} × {} ",
                gpus.len(),
                model.trim_start_matches("NVIDIA ")
            );
        }
        let shared_model = gpus.iter().all(|g| g["name"] == model);
        if !shared_model {
            bar_width = bar_width.saturating_sub(8).max(4);
        }
        let load_width = if width >= 55 { bar_width } else { 0 } + 8;
        let memory_width = if width >= 66 { bar_width } else { 0 } + 13;
        let device_heading = if shared_model {
            ""
        } else {
            "Device            "
        };
        let fixed = 4
            + device_heading.len()
            + load_width
            + memory_width
            + 4
            + if wide { 7 } else { 0 }
            + if owners { 19 } else { 0 };
        let gap = (width as usize)
            .saturating_sub(if wide { 6 } else { 4 })
            .saturating_sub(fixed)
            / 2;
        let load_width = load_width + gap;
        let memory_width = memory_width + gap;
        let mut headings = format!(
            "{:<4}{device_heading}{:<load_width$}{:<memory_width$}{:>4}",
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
            if !shared_model {
                let name = gpu["name"]
                    .as_str()
                    .unwrap_or("")
                    .trim_start_matches("NVIDIA ");
                spans.push(Span::styled(
                    format!("{:<18}", name.chars().take(16).collect::<String>()),
                    MUTED,
                ));
            }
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
            spans.push(Span::raw(" ".repeat(gap)));
            if width >= 66 {
                spans.extend(meter(
                    memory,
                    bar_width,
                    if memory.unwrap_or(0.0) >= 90.0 {
                        Color::Rgb(255, 209, 132)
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
            spans.push(Span::raw(" ".repeat(gap)));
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
        if width >= 100 { 2 } else { 1 },
    );
    buffer
}
#[cfg(test)]
mod tests {
    #[test]
    fn compact_cards_keep_all_quotas_and_gpus_without_source_footers() {
        use crate::data::{Provider, Quota};
        use clap::Parser;
        use serde_json::json;
        let args = crate::Args::parse_from(["usage"]);
        let mut providers = vec![Provider::new("claude"), Provider::new("codex")];
        for p in &mut providers {
            p.quota_source = "api".into();
            p.quota_note = "Cached · retry later".into();
            p.primary_quota = Some(Quota {
                label: "5h Window".into(),
                used_percent: Some(42.0),
                resets_at: Some(1796235300.0),
                window_minutes: 300,
            });
            p.secondary_quota = Some(Quota {
                label: "7d Weekly".into(),
                used_percent: Some(25.0),
                resets_at: Some(1796235300.0),
                window_minutes: 10080,
            });
        }
        let gpu = json!({"gpus":(0..8).map(|i|json!({"index":i,"name":"NVIDIA Test","memory.used":1024,"memory.total":2048,"utilization.gpu":42,"temperature.gpu":60,"users":{}})).collect::<Vec<_>>()});
        let normal = super::content(&providers, &gpu, "", 119, u16::MAX, 0, &args);
        let compact = super::content(&providers, &gpu, "", 119, 23, 0, &args);
        assert!(compact.area.height < normal.area.height);
        assert_eq!(
            compact[(118, 2)].symbol(),
            "╮",
            "odd-width provider cards must align with the GPU card"
        );
        assert!(
            compact.area.height <= 30,
            "compact cards must keep the dashboard within 30 rows"
        );
        let text = compact
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        for expected in [
            "Claude Code",
            "Codex CLI",
            "GPUs",
            "58.0%",
            "75.0%",
            "12/03 (Thu) 03:15 KST",
        ] {
            assert!(text.contains(expected), "{expected}");
        }
        assert_eq!(text.matches("1.0/2.0").count(), 8);
        for removed in ["Cached", "Usage API", "Session logs"] {
            assert!(!text.contains(removed));
        }
        let mut card = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 30, 5));
        use ratatui::widgets::Widget;
        super::panel_block(ratatui::text::Line::raw(" Title "), "").render(card.area, &mut card);
        for ((x, y), symbol) in [((0, 0), "╭"), ((29, 0), "╮"), ((0, 4), "╰"), ((29, 4), "╯")]
        {
            assert_eq!(card[(x, y)].symbol(), symbol);
            assert_eq!(card[(x, y)].bg, ratatui::style::Color::Reset);
        }
    }
    #[test]
    fn responsive_layout_keeps_quotas_and_gpu_values() {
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
        for (arguments, expected) in [
            (vec!["usage"], "58.0%"),
            (vec!["usage", "--left"], "58.0%"),
            (vec!["usage", "--remaining=false"], "42.0%"),
        ] {
            let args = crate::Args::parse_from(arguments);
            for width in [40, 55, 80, 120] {
                let buffer =
                    super::content(&[provider.clone()], &gpu, "", width, u16::MAX, 0, &args);
                let text = buffer
                    .content
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<String>();
                assert!(text.contains(expected));
                assert!(text.contains("12/03 (Thu) 03:15 KST"));
                assert!(text.contains("1.0/2.0"));
            }
        }
    }
    #[test]
    fn kst_crosses_midnight() {
        assert_eq!(super::kst(1796235300.0, "%m/%d %H:%M"), "12/03 03:15");
    }
}
