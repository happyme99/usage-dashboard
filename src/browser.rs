use crate::{
    data::{self, Provider},
    start_workers, Args, Update,
};
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const HTML: &str = include_str!("../web/index.html");
const BANNER: &str = include_str!("../web/molecular-banner.html");

fn token() -> io::Result<String> {
    let mut bytes = [0u8; 24];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}
fn response(
    stream: &mut TcpStream,
    status: &str,
    kind: &str,
    body: &[u8],
    allow_frame: bool,
) -> io::Result<()> {
    let ancestors = if allow_frame { "'self'" } else { "'none'" };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; frame-ancestors {ancestors}; base-uri 'none'\r\nConnection: close\r\n\r\n", body.len())?;
    stream.write_all(body)
}
fn request(stream: &TcpStream) -> io::Result<(String, String)> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    let mut reader = BufReader::new(stream.take(8192));
    reader.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    Ok((
        words.next().unwrap_or("").into(),
        words.next().unwrap_or("").into(),
    ))
}
pub fn serve(args: &Args) -> io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let secret = token()?;
    let base = format!("/{secret}/");
    println!("http://127.0.0.1:{}{base}", listener.local_addr()?.port());
    io::stdout().flush()?;
    let workers = start_workers(args);
    let mut providers = vec![Provider::new("claude"), Provider::new("codex")];
    let mut apis = vec![];
    let mut gpu = Value::Null;
    let mut visited = false;
    let mut last_request = Instant::now();
    loop {
        for update in workers.rx.try_iter() {
            match update {
                Update::Ai(value) => providers = value,
                Update::Gpu(value) => gpu = value,
                Update::Api(values) => apis = values,
            }
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let Ok((method, path)) = request(&stream) else {
                    continue;
                };
                if path != base
                    && path != format!("{base}banner")
                    && path != format!("{base}api/snapshot")
                    && path != format!("{base}api/refresh")
                {
                    let _ = response(
                        &mut stream,
                        "404 Not Found",
                        "text/plain",
                        b"Not found",
                        false,
                    );
                    continue;
                }
                let (status, kind, body, allow_frame) = match (
                    method.as_str(),
                    path.strip_prefix(&base).unwrap_or(""),
                ) {
                    ("GET", "") => {
                        visited = true;
                        last_request = Instant::now();
                        (
                            "200 OK",
                            "text/html; charset=utf-8",
                            HTML.as_bytes().to_vec(),
                            false,
                        )
                    }
                    ("GET", "banner") => (
                        "200 OK",
                        "text/html; charset=utf-8",
                        BANNER.as_bytes().to_vec(),
                        true,
                    ),
                    ("GET", "api/snapshot") => {
                        visited = true;
                        last_request = Instant::now();
                        let mut display = providers.clone();
                        data::apply_apis(&mut display, &apis);
                        let value = json!({
                            "providers":display, "gpu":gpu["gpu"], "gpu_error":gpu["gpu_error"],
                            "updated_at":data::now(), "interval":args.interval, "offline":args.offline,
                            "remaining":args.remaining, "window":args.window,
                        });
                        (
                            "200 OK",
                            "application/json",
                            serde_json::to_vec(&value)?,
                            false,
                        )
                    }
                    ("POST", "api/refresh") => {
                        workers.refresh();
                        ("202 Accepted", "application/json", b"{}".to_vec(), false)
                    }
                    _ => (
                        "405 Method Not Allowed",
                        "text/plain",
                        b"Method not allowed".to_vec(),
                        false,
                    ),
                };
                let _ = response(&mut stream, status, kind, &body, allow_frame);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(40))
            }
            Err(error) => return Err(error),
        }
        if last_request.elapsed() > Duration::from_secs(if visited { 120 } else { 600 }) {
            return Ok(());
        }
    }
}
pub fn launch(args: &Args) -> io::Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args([
        "--serve",
        "-i",
        &args.interval.to_string(),
        "-w",
        &args.window,
    ]);
    if args.offline {
        command.arg("--offline");
    }
    command.arg(format!("--remaining={}", args.remaining));
    command.process_group(0);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let output = child.stdout.take().expect("piped stdout");
    let mut url = String::new();
    BufReader::new(output).read_line(&mut url)?;
    let url = url.trim();
    if !url.starts_with("http://127.0.0.1:") {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::other("Unable to start browser dashboard"));
    }
    println!("Usage dashboard  {url}");
    if std::env::var("TERM_PROGRAM").as_deref() == Ok("vscode") {
        let _ = Command::new("code")
            .args(["--open-url", url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        println!(
            "VS Code SSH: forward port {} in the Ports panel, then open the link.",
            url.split(':')
                .nth(2)
                .unwrap_or("")
                .split('/')
                .next()
                .unwrap_or("")
        );
    } else if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
    {
        let _ = Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    println!("Use Float in the browser for a movable, resizable monitor window. Close its tabs to stop monitoring.");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_loopback_paths_and_response_headers() {
        let first = token().unwrap();
        assert_eq!(first.len(), 48);
        assert_ne!(first, token().unwrap());
        for allow_frame in [false, true] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let address = listener.local_addr().unwrap();
            let sender = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let (method, path) = request(&stream).unwrap();
                assert_eq!((method.as_str(), path.as_str()), ("GET", "/unknown"));
                response(
                    &mut stream,
                    "404 Not Found",
                    "text/plain",
                    b"Not found",
                    allow_frame,
                )
                .unwrap();
            });
            let mut stream = TcpStream::connect(address).unwrap();
            stream
                .write_all(b"GET /unknown HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .unwrap();
            let mut result = String::new();
            let _ = stream.read_to_string(&mut result);
            assert!(result.contains("404 Not Found"));
            assert!(result.contains("Cache-Control: no-store"));
            assert!(result.contains(if allow_frame {
                "frame-ancestors 'self'"
            } else {
                "frame-ancestors 'none'"
            }));
            sender.join().unwrap();
        }
    }
}
