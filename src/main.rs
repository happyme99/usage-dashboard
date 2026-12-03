mod browser;
mod data;
mod discovery;
mod gpu;
mod graphics;
mod raster;
mod ui;
mod vscode;

use clap::Parser;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use data::{Api, Collector, Provider};
use ratatui::{
    backend::CrosstermBackend,
    buffer::Buffer,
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
    #[arg(long, alias = "left", default_value_t = true, action = clap::ArgAction::Set,
        num_args = 0..=1, default_missing_value = "true")]
    remaining: bool,
    #[arg(short='w',long,default_value="5h",value_parser=["5h","24h","7d"])]
    window: String,
    #[arg(short = 'i', long, default_value = "2")]
    interval: f64,
    #[arg(
        long,
        alias = "dock",
        help = "Open the dashboard in a separate browser window"
    )]
    web: bool,
    #[arg(long, help = "Show the monitor beside the terminal in VS Code")]
    vscode: bool,
    #[arg(long, hide = true)]
    serve: bool,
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
    if args.serve {
        browser::serve(&args)?;
        return Ok(());
    }
    if args.vscode {
        vscode::launch(&args)?;
        return Ok(());
    }
    if args.web {
        browser::launch(&args)?;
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
                u16::MAX,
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
    let result = crossterm::execute!(io::stdout(), EnableMouseCapture)
        .and_then(|()| interactive(&mut terminal, &mut args));
    let mouse_restore = crossterm::execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    mouse_restore?;
    if result? {
        vscode::launch(&args)?;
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
struct Workers {
    rx: mpsc::Receiver<Update>,
    ai_tx: mpsc::SyncSender<()>,
    gpu_tx: mpsc::SyncSender<()>,
    api_tx: mpsc::SyncSender<()>,
}
impl Workers {
    fn refresh(&self) {
        let _ = self.ai_tx.try_send(());
        let _ = self.gpu_tx.try_send(());
        let _ = self.api_tx.try_send(());
    }
}
fn start_workers(args: &Args) -> Workers {
    let (tx, rx) = mpsc::sync_channel(4);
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
    Workers {
        rx,
        ai_tx,
        gpu_tx,
        api_tx,
    }
}
fn interactive(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    args: &mut Args,
) -> io::Result<bool> {
    let (mut graphics, mut pending_events) = graphics::Graphics::detect()?;
    let workers = start_workers(args);
    let mut providers = vec![Provider::new("claude"), Provider::new("codex")];
    let mut apis = vec![];
    let mut gpu = Value::Null;
    let mut window = window_index(&args.window);
    let mut last_draw = Instant::now() - Duration::from_secs(2);
    let mut last_content = last_draw;
    let started = Instant::now();
    let mut body = Buffer::empty(ratatui::layout::Rect::default());
    let mut artwork = Buffer::empty(ratatui::layout::Rect::default());
    let mut animated = false;
    let mut image_layout = None;
    let mut dirty = true;
    loop {
        if let Some(graphics) = &mut graphics {
            graphics.flush_expired_reply(&mut pending_events);
        }
        for update in workers.rx.try_iter() {
            match update {
                Update::Ai(value) => providers = value,
                Update::Gpu(value) => gpu = value,
                Update::Api(values) => apis = values,
            }
            dirty = true;
        }
        if dirty || last_content.elapsed() >= Duration::from_secs(1) {
            let mut display = providers.clone();
            data::apply_apis(&mut display, &apis);
            let size = terminal.size()?;
            let preferred_art = if graphics.is_some() {
                graphics::height(size.width.saturating_sub(2)).saturating_add(3)
            } else {
                15
            };
            body = ui::content(
                &display,
                &gpu["gpu"],
                gpu["gpu_error"].as_str().unwrap_or(""),
                size.width,
                size.height.saturating_sub(preferred_art.saturating_add(2)),
                window,
                args,
            );
            last_content = Instant::now();
            dirty = true;
        }
        let draw_interval = if animated && graphics.is_some() {
            Duration::from_millis(33)
        } else if animated {
            Duration::from_millis(80)
        } else {
            Duration::from_secs(1)
        };
        if dirty || last_draw.elapsed() >= draw_interval {
            let layout = (terminal.size()?, body.area.height);
            if image_layout.is_some_and(|previous| previous != layout) {
                if let Some(graphics) = &mut graphics {
                    graphics.clear()?;
                    // Erase stale image tiles before text is repainted or the plot moves.
                    terminal.clear()?;
                }
            }
            let mut image_placement = None;
            terminal.draw(|frame| {
                let area = frame.area();
                let height = area.height.saturating_sub(1);
                if body.area.height > height {
                    animated = false;
                    frame.render_widget(
                        Paragraph::new(format!("Enlarge the terminal ({} rows needed) or press d for the sidebar. q Quit",body.area.height.saturating_add(5)))
                            .wrap(ratatui::widgets::Wrap { trim: true }).style(Style::default().fg(ui::MUTED)),
                        area,
                    );
                    return;
                }
                for y in 0..body.area.height {
                    for x in 0..area.width.min(body.area.width) {
                        frame.buffer_mut()[(x,y)] = body[(x,y)].clone();
                    }
                }
                let art_top = body.area.height.saturating_add(1);
                let spare = height.saturating_sub(art_top);
                let preferred = if graphics.is_some() { graphics::height(area.width.saturating_sub(2)).saturating_add(3) } else { 15 };
                let art_height = spare.min(preferred);
                animated = area.width >= 40 && art_height >= 4;
                if animated {
                    artwork.resize(ratatui::layout::Rect::new(0,0,area.width,art_height));
                    artwork.reset();
                    let elapsed = started.elapsed().as_secs_f64();
                    if graphics.is_some() {
                        let scene = discovery::panel(artwork.area,&mut artwork,elapsed);
                        let scene = graphics::fit(scene);
                        image_placement = Some(graphics::Placement {
                            area: ratatui::layout::Rect::new(scene.x,art_top+scene.y,scene.width,scene.height),
                            skip_rows: 0,
                            total_rows: scene.height,
                        });
                    } else {
                        discovery::render(artwork.area,&mut artwork,elapsed);
                    }
                    for y in 0..art_height {
                        for x in 0..area.width {
                            frame.buffer_mut()[(x,art_top+y)] = artwork[(x,y)].clone();
                        }
                    }
                }
                let keys = if area.width < 90 {
                    "q Quit  r m t  d Sidebar"
                } else {
                    "q Quit   r Refresh   m Used/Left   t Tokens   d Sidebar"
                };
                let mode = if graphics.is_some() {
                    "Live HD"
                } else {
                    "Dots"
                };
                let footer = format!("{keys}  {mode}");
                frame.render_widget(
                    Paragraph::new(Line::from(footer)).style(Style::default().fg(Color::Gray)),
                    ratatui::layout::Rect::new(0, area.height.saturating_sub(1), area.width, 1),
                );
            })?;
            if let Some(graphics) = &mut graphics {
                if let Some(placement) = image_placement {
                    graphics.draw(placement, started.elapsed())?;
                } else {
                    graphics.clear()?;
                }
            }
            image_layout = Some(layout);
            dirty = false;
            last_draw = Instant::now();
        }
        let input = if let Some(event) = pending_events.pop_front() {
            event
        } else {
            if !event::poll(
                draw_interval
                    .saturating_sub(last_draw.elapsed())
                    .min(Duration::from_millis(100)),
            )? {
                continue;
            }
            let input = event::read()?;
            if let Some(graphics) = &mut graphics {
                if graphics.consume_reply(&input, &mut pending_events) {
                    continue;
                }
            }
            input
        };
        match input {
            Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                KeyCode::Char('q') => return Ok(false),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    return Ok(false)
                }
                KeyCode::Char('r') => {
                    workers.refresh();
                }
                KeyCode::Char('m') => args.remaining = !args.remaining,
                KeyCode::Char('t') => {
                    window = (window + 1) % 3;
                    args.window = ["5h", "24h", "7d"][window].into();
                }
                KeyCode::Char('d') => return Ok(true),
                _ => continue,
            },
            Event::Resize(_, _) => {
                if let Some(graphics) = &mut graphics {
                    graphics.clear()?;
                }
                terminal.autoresize()?;
                terminal.clear()?;
            }
            _ => continue,
        }
        dirty = true;
    }
}
