use crate::{
    discovery,
    raster::{Raster, HEIGHT, WIDTH},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use crossterm::event::{self, Event, KeyCode, KeyModifiers};
use flate2::{write::ZlibEncoder, Compression};
use ratatui::layout::Rect;
use std::{
    collections::VecDeque,
    io::{self, Write},
    time::{Duration, Instant},
};

fn render_frame(
    image: &mut Raster,
    elapsed: Duration,
    compressed: &mut Vec<u8>,
    encoded: &mut String,
) -> io::Result<()> {
    discovery::render_pixels(image, elapsed.as_secs_f64());
    compressed.clear();
    let mut encoder = ZlibEncoder::new(std::mem::take(compressed), Compression::fast());
    encoder.write_all(&image.pixels)?;
    *compressed = encoder.finish()?;
    encoded.clear();
    STANDARD.encode_string(compressed, encoded);
    Ok(())
}
fn alt(event: &Event, ch: char) -> bool {
    matches!(event,Event::Key(key) if key.code==KeyCode::Char(ch) && key.modifiers.contains(KeyModifiers::ALT))
}
fn reply(events: &[Event]) -> Option<(u32, bool)> {
    if !events.first().is_some_and(|event| alt(event, '_'))
        || !events.last().is_some_and(|event| alt(event, '\\'))
    {
        return None;
    }
    let body: Option<String> = events[1..events.len() - 1]
        .iter()
        .map(|event| match event {
            Event::Key(key)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL) =>
            {
                match key.code {
                    KeyCode::Char(ch) if ch.is_ascii() => Some(ch),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect();
    let body = body?;
    let (identity, status) = body.split_once(';')?;
    let id = identity
        .strip_prefix('G')?
        .split(',')
        .find_map(|field| field.strip_prefix("i="))?
        .parse()
        .ok()?;
    Some((id, status == "OK"))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub area: Rect,
    pub skip_rows: u16,
    pub total_rows: u16,
}
pub fn height(columns: u16) -> u16 {
    let cell_aspect = crossterm::terminal::window_size()
        .ok()
        .filter(|size| size.width > 0 && size.height > 0 && size.columns > 0 && size.rows > 0)
        .map(|size| {
            size.width as f64 * size.rows as f64 / (size.height as f64 * size.columns as f64)
        })
        .unwrap_or(0.5);
    (columns as f64 * cell_aspect * HEIGHT as f64 / WIDTH as f64)
        .round()
        .max(1.0) as u16
}
pub fn fit(area: Rect) -> Rect {
    if area.is_empty() {
        return area;
    }
    let preferred = height(area.width);
    let rows = area.height.min(preferred);
    let columns = ((area.width as u32 * rows as u32 / preferred as u32) as u16).max(1);
    Rect::new(
        area.x + (area.width - columns) / 2,
        area.y + (area.height - rows) / 2,
        columns,
        rows,
    )
}
pub struct Graphics {
    ids: [u32; 2],
    next: usize,
    visible: bool,
    image: Raster,
    compressed: Vec<u8>,
    encoded: String,
    wire: Vec<u8>,
    waiting: Option<u32>,
    response: Vec<Event>,
    response_at: Instant,
}
impl Graphics {
    pub fn detect() -> io::Result<(Option<Self>, VecDeque<Event>)> {
        let mut pending = VecDeque::new();
        let program = std::env::var("TERM_PROGRAM").unwrap_or_default();
        if std::env::var_os("TMUX").is_some()
            || !(matches!(program.as_str(), "vscode" | "WezTerm" | "ghostty" | "kitty")
                || std::env::var_os("KITTY_WINDOW_ID").is_some())
        {
            return Ok((None, pending));
        }
        let id = std::process::id().saturating_mul(2).saturating_add(1);
        let mut output = io::stdout().lock();
        write!(output, "\x1b_Ga=q,i={id},f=24,s=1,v=1;AAAA\x1b\\")?;
        output.flush()?;
        drop(output);
        let deadline = Instant::now() + Duration::from_millis(500);
        let mut held = Vec::new();
        while Instant::now() < deadline
            && event::poll(deadline.saturating_duration_since(Instant::now()))?
        {
            let event = event::read()?;
            if held.is_empty() && !alt(&event, '_') {
                pending.push_back(event);
                continue;
            }
            let end = alt(&event, '\\');
            held.push(event);
            if end {
                if let Some((response_id, supported)) = reply(&held) {
                    if response_id != id {
                        held.clear();
                        continue;
                    }
                    return Ok((
                        supported.then_some(Self {
                            ids: [id, id + 1],
                            next: 0,
                            visible: false,
                            image: Raster::new(),
                            compressed: Vec::new(),
                            encoded: String::new(),
                            wire: Vec::new(),
                            waiting: None,
                            response: Vec::new(),
                            response_at: Instant::now(),
                        }),
                        pending,
                    ));
                }
            }
            if end || held.len() > 256 {
                pending.extend(held.drain(..));
            }
        }
        // Keep keys and resize events received while probing; never swallow startup input.
        pending.extend(held);
        Ok((None, pending))
    }
    pub fn flush_expired_reply(&mut self, pending: &mut VecDeque<Event>) {
        if !self.response.is_empty() && self.response_at.elapsed() > Duration::from_millis(250) {
            pending.extend(self.response.drain(..));
        }
    }
    pub fn consume_reply(&mut self, event: &Event, pending: &mut VecDeque<Event>) -> bool {
        self.flush_expired_reply(pending);
        if self.response.is_empty() {
            if !alt(event, '_') {
                return false;
            }
            self.response_at = Instant::now();
        }
        self.response.push(event.clone());
        if alt(event, '\\') {
            if let Some((id, _)) = reply(&self.response) {
                if self.waiting == Some(id) {
                    self.waiting = None;
                }
                self.response.clear();
            } else {
                pending.extend(self.response.drain(..));
            }
        } else if self.response.len() > 256 {
            pending.extend(self.response.drain(..));
        }
        true
    }
    pub fn draw(&mut self, placement: Placement, elapsed: Duration) -> io::Result<()> {
        // One outstanding frame bounds the SSH/client queue without blocking input on its reply.
        if self.waiting.is_some() {
            return Ok(());
        }
        render_frame(
            &mut self.image,
            elapsed,
            &mut self.compressed,
            &mut self.encoded,
        )?;
        self.wire.clear();
        let id = self.ids[self.next];
        write_frame(&mut self.wire, id, placement, &self.encoded)?;
        let old = self.ids[1 - self.next];
        write!(&mut self.wire, "\x1b_Ga=d,d=I,i={old},q=2;\x1b\\")?;
        let mut output = io::stdout().lock();
        output.write_all(&self.wire)?;
        output.flush()?;
        self.waiting = Some(id);
        self.next = 1 - self.next;
        self.visible = true;
        Ok(())
    }
    pub fn clear(&mut self) -> io::Result<()> {
        if !self.visible {
            return Ok(());
        }
        let mut output = io::stdout().lock();
        for id in self.ids {
            write!(output, "\x1b_Ga=d,d=I,i={id},q=2;\x1b\\")?;
        }
        output.flush()?;
        self.visible = false;
        Ok(())
    }
}
impl Drop for Graphics {
    fn drop(&mut self) {
        let _ = self.clear();
    }
}
fn write_frame(
    output: &mut impl Write,
    id: u32,
    placement: Placement,
    payload: &str,
) -> io::Result<()> {
    let Placement {
        area,
        skip_rows,
        total_rows,
    } = placement;
    if area.is_empty() || total_rows == 0 || skip_rows >= total_rows {
        return Ok(());
    }
    let source_y = HEIGHT as u32 * skip_rows as u32 / total_rows as u32;
    let source_end = (HEIGHT as u32 * (skip_rows as u32 + area.height as u32) / total_rows as u32)
        .min(HEIGHT as u32);
    let source_h = (source_end - source_y).max(1);
    write!(output, "\x1b7\x1b[{};{}H", area.y + 1, area.x + 1)?;
    for (index, chunk) in payload.as_bytes().chunks(4096).enumerate() {
        let more = u8::from((index + 1) * 4096 < payload.len());
        if index == 0 {
            write!(output,"\x1b_Ga=T,f=24,o=z,s={WIDTH},v={HEIGHT},i={id},p=1,q=0,C=1,c={},r={},x=0,y={source_y},w={WIDTH},h={source_h},m={more};",area.width,area.height)?;
        } else {
            write!(output, "\x1b_Gq=0,m={more};")?;
        }
        output.write_all(chunk)?;
        output.write_all(b"\x1b\\")?;
    }
    output.write_all(b"\x1b8")
}
#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEvent;
    #[test]
    fn a_short_viewport_shrinks_the_whole_scene_instead_of_cropping_it() {
        for area in [
            Rect::new(1, 2, 117, 20),
            Rect::new(1, 2, 117, 9),
            Rect::new(2, 3, 50, 3),
            Rect::default(),
        ] {
            let fitted = fit(area);
            assert_eq!(fitted.intersection(area), fitted);
            if !area.is_empty() {
                assert!(!fitted.is_empty());
                assert!((fitted.x - area.x) * 2 + fitted.width >= area.width - 1);
                assert!((fitted.y - area.y) * 2 + fitted.height >= area.height - 1);
            }
        }
        assert!(fit(Rect::new(0, 0, 117, 4)).width < 117);
    }
    fn response(body: &str) -> Vec<Event> {
        let mut events = vec![Event::Key(KeyEvent::new(
            KeyCode::Char('_'),
            KeyModifiers::ALT,
        ))];
        events.extend(
            body.chars()
                .map(|ch| Event::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))),
        );
        events.push(Event::Key(KeyEvent::new(
            KeyCode::Char('\\'),
            KeyModifiers::ALT,
        )));
        events
    }
    fn graphics() -> Graphics {
        Graphics {
            ids: [42, 43],
            next: 0,
            visible: false,
            image: Raster::new(),
            compressed: Vec::new(),
            encoded: String::new(),
            wire: Vec::new(),
            waiting: Some(42),
            response: Vec::new(),
            response_at: Instant::now(),
        }
    }
    #[test]
    fn image_replies_are_not_keyboard_shortcuts_and_only_release_the_matching_frame() {
        assert_eq!(reply(&response("Gi=42;OK")), Some((42, true)));
        assert_eq!(reply(&response("Gi=42,p=1;OK")), Some((42, true)));
        assert_eq!(
            reply(&response("Gi=42;EINVAL:unsupported")),
            Some((42, false))
        );
        assert_eq!(reply(&response("user input")), None);
        let mut graphics = graphics();
        let mut pending = VecDeque::new();
        graphics
            .draw(
                Placement {
                    area: Rect::new(0, 0, 119, 12),
                    skip_rows: 0,
                    total_rows: 12,
                },
                Duration::ZERO,
            )
            .unwrap();
        assert!(
            graphics.encoded.is_empty(),
            "waiting for the terminal must skip rendering and transmission"
        );
        for event in response("Gi=41;OK") {
            assert!(graphics.consume_reply(&event, &mut pending));
        }
        assert_eq!(graphics.waiting, Some(42));
        let key = Event::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(
            !graphics.consume_reply(&key, &mut pending),
            "quit must work while a frame is outstanding"
        );
        for event in response("Gi=42,p=1;OK") {
            assert!(graphics.consume_reply(&event, &mut pending));
        }
        assert_eq!(graphics.waiting, None);
        assert!(pending.is_empty());
        graphics.waiting = Some(42);
        for event in response("Gi=42;EINVAL:q m d") {
            assert!(graphics.consume_reply(&event, &mut pending));
        }
        assert_eq!(graphics.waiting, None);
        assert!(pending.is_empty());
        let unknown = response("user input");
        for event in &unknown {
            assert!(graphics.consume_reply(event, &mut pending));
        }
        assert_eq!(pending.into_iter().collect::<Vec<_>>(), unknown);
    }
    #[test]
    fn an_incomplete_reply_cannot_hold_a_later_quit_key() {
        let mut graphics = graphics();
        graphics.response.push(response("")[0].clone());
        graphics.response_at = Instant::now() - Duration::from_secs(1);
        let mut pending = VecDeque::new();
        assert!(!graphics.consume_reply(
            &Event::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            &mut pending
        ));
        assert_eq!(pending.len(), 1);
        assert!(graphics.response.is_empty());
        pending.clear();
        assert!(graphics.consume_reply(&response("")[0], &mut pending));
        let quit = Event::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(graphics.consume_reply(&quit, &mut pending));
        graphics.response_at = Instant::now() - Duration::from_secs(1);
        graphics.flush_expired_reply(&mut pending);
        assert_eq!(
            pending.back(),
            Some(&quit),
            "a partial reply must expire even without another key"
        );
    }
    #[test]
    fn live_rgb_frames_round_trip_and_chunked_crop_stays_inside_banner() {
        use std::io::Read;
        let mut image = Raster::new();
        let mut compressed = Vec::new();
        let mut encoded = String::new();
        render_frame(
            &mut image,
            Duration::from_secs_f64(0.12345),
            &mut compressed,
            &mut encoded,
        )
        .unwrap();
        let mut pixels = Vec::new();
        flate2::read::ZlibDecoder::new(STANDARD.decode(&encoded).unwrap().as_slice())
            .read_to_end(&mut pixels)
            .unwrap();
        assert_eq!(pixels, image.pixels);
        assert_eq!(pixels.len(), WIDTH * HEIGHT * 3);
        assert!(
            encoded.len() < 160_000,
            "sparse frames should remain compact over SSH"
        );
        let placement = Placement {
            area: Rect::new(0, 30, 122, 8),
            skip_rows: 3,
            total_rows: 15,
        };
        let mut output = Vec::new();
        write_frame(&mut output, 42, placement, &encoded).unwrap();
        let wire = std::str::from_utf8(&output).unwrap();
        assert!(wire.starts_with("\x1b7\x1b[31;1H"));
        assert!(wire.contains("f=24,o=z,s=1104,v=258"));
        assert!(wire.contains("c=122,r=8,x=0,y=51,w=1104,h=138"));
        let mut payload = String::new();
        for command in wire.split("\x1b_G").skip(1) {
            let (header, rest) = command.split_once(';').unwrap();
            let part = rest.split_once("\x1b\\").unwrap().0;
            assert!(part.len() <= 4096);
            assert_eq!(part.len() % 4, 0);
            payload.push_str(part);
            assert!(header.contains("q=0"));
        }
        assert_eq!(payload, encoded);
        output.clear();
        write_frame(
            &mut output,
            42,
            Placement {
                area: Rect::default(),
                ..placement
            },
            &encoded,
        )
        .unwrap();
        assert!(output.is_empty());
    }
}
