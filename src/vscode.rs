use crate::{data, Args};
use serde_json::json;
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    time::Duration,
};

pub fn launch(args: &Args) -> io::Result<()> {
    let directory = data::home().join(".cache/usage-dashboard/vscode");
    let cwd = env::current_dir()?;
    let mut windows = Vec::new();
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            let descriptor = data::read_json(&entry.path());
            let Some(socket) = descriptor["socket"].as_str() else {
                continue;
            };
            let score = descriptor["folders"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|folder| folder.as_str())
                .filter(|folder| cwd.starts_with(folder))
                .map(str::len)
                .max()
                .unwrap_or(0);
            windows.push((
                score,
                descriptor["created"].as_u64().unwrap_or(0),
                socket.to_string(),
            ));
        }
    }
    windows.sort_by_key(|(score, created, _)| std::cmp::Reverse((*score, *created)));
    let message = json!({
        "type":"open", "interval":args.interval, "window":args.window,
        "remaining":args.remaining, "offline":args.offline,
    });
    for (_, _, socket) in windows {
        let Ok(mut stream) = UnixStream::connect(socket) else {
            continue;
        };
        stream.set_read_timeout(Some(Duration::from_secs(15)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        writeln!(stream, "{message}")?;
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line)?;
        let response: serde_json::Value = serde_json::from_str(&line).map_err(io::Error::other)?;
        if response["ok"] == true {
            println!("Usage monitor opened beside the terminal in VS Code.");
            return Ok(());
        }
        return Err(io::Error::other(
            response["error"]
                .as_str()
                .unwrap_or("Unable to show the VS Code monitor"),
        ));
    }
    Err(io::Error::other("Run Usage: Show Monitor in the VS Code Command Palette. If missing, install vscode/usage-dashboard.vsix and reload VS Code once."))
}
