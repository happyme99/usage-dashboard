mod data;
mod dock;
mod gpu;
mod ui;

use clap::Parser;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use data::{Api, Collector, Provider};
use ratatui::{
    backend::CrosstermBackend,
    style::{Color, Style},
    text::Line,
    widgets::Paragraph,
    Terminal,
};
use serde_json::{json, Value};
use std::{
    io::{self, IsTerminal},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(Parser, Clone, Debug)]
#[command(
    name = "usage",
    version,
    about = "Claude Code, Codex CLI, and NVIDIA GPU usage in one terminal"
)]
pub struct Args {
    #[arg(long)]
    once: bool,
    #[arg(long)]
    json: bool,
    #[arg(long)]
    offline: bool,
    #[arg(long, alias = "left")]
    remaining: bool,
    #[arg(short='w',long,default_value="5h",value_parser=["5h","24h","7d"])]
    window: String,
    #[arg(short = 'i', long, default_value = "2")]
    interval: f64,
    #[arg(long, help = "Start a resizable top-right tmux monitor")]
    dock: bool,
    #[arg(long, hide = true)]
    compact: bool,
    #[arg(long, hide = true)]
    gpu_worker: bool,
}
enum Update {
    Ai(Vec<Provider>),
    Gpu(Value),
    Api(Vec<Api>),
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = Args::parse();
    if args.gpu_worker {
        gpu::worker()?;
        return Ok(());
    }
    if !args.interval.is_finite() || args.interval < 0.5 {
        return Err("--interval must be at least 0.5 seconds".into());
    }
    if args.dock && !dock::in_tmux() {
        dock::outside(&args)?;
        return Ok(());
    }
    if args.once || args.json || !io::stdout().is_terminal() || !io::stdin().is_terminal() {
        let gpu = thread::spawn(sample_gpu_once);
        let root = data::home();
        let api_root = root.clone();
        let offline = args.offline;
        let apis = thread::spawn(move || {
            if offline {
                vec![]
            } else {
                data::fetch_apis(&api_root)
            }
        });
        let mut providers = Collector::new(root).collect(args.offline);
        data::apply_apis(
            &mut providers,
            &apis.join().map_err(|_| "API worker panicked")?,
        );
        let gpu = gpu.join().map_err(|_| "GPU worker panicked")?;
        let snapshot = json!({"providers":providers,"gpu":gpu["gpu"],"gpu_error":gpu["gpu_error"]});
        if args.json {
            println!("{}", serde_json::to_string_pretty(&snapshot)?);
        } else {
            let width = crossterm::terminal::size().map(|s| s.0).unwrap_or(120);
            let buffer = ui::content(
                &providers,
                &snapshot["gpu"],
                snapshot["gpu_error"].as_str().unwrap_or(""),
                width,
                window_index(&args.window),
                &args,
            );
            for y in 0..buffer.area.height {
                let line = (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>();
                println!("{}", line.trim_end());
            }
        }
        return Ok(());
    }
    let mut terminal = ratatui::init();
    let result = interactive(&mut terminal, &mut args);
    ratatui::restore();
    if result? {
        dock::outside(&args)?;
    }
    Ok(())
}
fn sample_gpu_once() -> Value {
    gpu::GpuWorker::start()
        .map_err(|e| e.to_string())
        .and_then(|mut worker| worker.sample())
        .unwrap_or_else(|error| json!({"gpu":null,"gpu_error":error}))
}
fn window_index(window: &str) -> usize {
    match window {
        "24h" => 1,
        "7d" => 2,
        _ => 0,
    }
}
fn interactive(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    args: &mut Args,
) -> io::Result<bool> {
    let (tx, rx) = mpsc::channel();
    let interval = Duration::from_secs_f64(args.interval);
    let (ai_tx, ai_rx) = mpsc::sync_channel::<()>(1);
    let (gpu_tx, gpu_rx) = mpsc::sync_channel::<()>(1);
    let (api_tx, api_rx) = mpsc::sync_channel::<()>(1);
    let sender = tx.clone();
    let offline = args.offline;
    thread::spawn(move || {
        let mut collector = Collector::new(data::home());
        loop {
            if sender.send(Update::Ai(collector.collect(offline))).is_err() {
                break;
            }
            if matches!(
                ai_rx.recv_timeout(interval),
                Err(mpsc::RecvTimeoutError::Disconnected)
            ) {
                break;
            }
        }
    });
    let sender = tx.clone();
    thread::spawn(move || {
        let mut worker = None;
        loop {
            if worker.is_none() {
                worker = gpu::GpuWorker::start().ok();
            }
            let result = worker
                .as_mut()
                .ok_or_else(|| "Unable to start GPU worker".into())
                .and_then(|w| w.sample());
            let value = match result {
                Ok(value) => {
                    if value["gpu"].is_null() {
                        worker = None;
                    }
                    value
                }
                Err(error) => {
                    worker = None;
                    json!({"gpu":null,"gpu_error":error})
                }
            };
            if sender.send(Update::Gpu(value)).is_err() {
                break;
            }
            if matches!(
                gpu_rx.recv_timeout(interval),
                Err(mpsc::RecvTimeoutError::Disconnected)
            ) {
                break;
            }
        }
    });
    if !args.offline {
        thread::spawn(move || {
            let root = data::home();
            loop {
                if tx.send(Update::Api(data::fetch_apis(&root))).is_err() {
                    break;
                }
                if matches!(
                    api_rx.recv_timeout(Duration::from_secs(60)),
                    Err(mpsc::RecvTimeoutError::Disconnected)
                ) {
                    break;
                }
            }
        });
    }
    let mut providers = vec![Provider::new("claude"), Provider::new("codex")];
    let mut apis = vec![];
    let mut gpu = Value::Null;
    let mut offset = 0u16;
    let mut window = window_index(&args.window);
    let mut notice = String::new();
    if args.dock && dock::in_tmux() {
        match dock::inside() {
            Ok(()) => args.compact = true,
            Err(e) => notice = e.to_string(),
        }
    }
    let mut last_draw = Instant::now() - Duration::from_secs(2);
    let mut dirty = true;
    loop {
        for update in rx.try_iter() {
            match update {
                Update::Ai(value) => providers = value,
                Update::Gpu(value) => gpu = value,
                Update::Api(values) => {
                    for (i, value) in values.into_iter().enumerate() {
                        if apis.len() <= i {
                            apis.push(value);
                        } else if value.data.is_null() {
                            apis[i].error = value.error;
                        } else {
                            apis[i] = value;
                        }
                    }
                }
            }
            dirty = true;
        }
        if dirty || last_draw.elapsed() >= Duration::from_secs(1) {
            let mut display = providers.clone();
            data::apply_apis(&mut display, &apis);
            terminal.draw(|frame| {
                let area = frame.area();
                let body = ui::content(
                    &display,
                    &gpu["gpu"],
                    gpu["gpu_error"].as_str().unwrap_or(""),
                    area.width,
                    window,
                    args,
                );
                let height = area.height.saturating_sub(1);
                offset = offset.min(body.area.height.saturating_sub(height));
                for y in 0..height.min(body.area.height) {
                    for x in 0..area.width {
                        frame.buffer_mut()[(x, y)] = body[(x, y + offset)].clone();
                    }
                }
                let keys = if area.width < 70 {
                    "q Quit  r m t  d Dock  z Zoom"
                } else {
                    "q Quit   r Refresh   m Used/Left   t Tokens   d Dock   z Zoom"
                };
                let footer = if notice.is_empty() {
                    format!("{keys}  j/k Scroll")
                } else {
                    notice.clone()
                };
                frame.render_widget(
                    Paragraph::new(Line::from(footer)).style(Style::default().fg(Color::Gray)),
                    ratatui::layout::Rect::new(0, area.height.saturating_sub(1), area.width, 1),
                );
            })?;
            dirty = false;
            last_draw = Instant::now();
        }
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        dirty = true;
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                notice.clear();
                match key.code {
                    KeyCode::Char('q') => return Ok(false),
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        return Ok(false)
                    }
                    KeyCode::Char('r') => {
                        let _ = ai_tx.try_send(());
                        let _ = gpu_tx.try_send(());
                        let _ = api_tx.try_send(());
                    }
                    KeyCode::Char('m') => args.remaining = !args.remaining,
                    KeyCode::Char('t') => {
                        window = (window + 1) % 3;
                        args.window = ["5h", "24h", "7d"][window].into();
                    }
                    KeyCode::Char('j') | KeyCode::Down => offset = offset.saturating_add(1),
                    KeyCode::Char('k') | KeyCode::Up => offset = offset.saturating_sub(1),
                    KeyCode::Char('z') => {
                        if let Err(error) = dock::zoom() {
                            notice = error.to_string();
                        }
                    }
                    KeyCode::Char('d') => {
                        if !dock::available() {
                            notice = "Install tmux to dock the monitor".into();
                        } else if args.compact && dock::in_tmux() {
                            notice = "Docked · z zoom · drag borders to resize".into();
                        } else if dock::in_tmux() {
                            match dock::inside() {
                                Ok(()) => args.compact = true,
                                Err(error) => notice = error.to_string(),
                            }
                        } else {
                            return Ok(true);
                        }
                    }
                    _ => {}
                }
            }
            Event::Resize(_, _) => {
                terminal.autoresize()?;
                terminal.clear()?;
            }
            _ => {}
        }
    }
}
