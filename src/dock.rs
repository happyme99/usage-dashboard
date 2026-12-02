use std::{env, io, os::unix::process::CommandExt, process::Command};

fn tmux(args: &[&str]) -> io::Result<String> {
    let output = Command::new("tmux").args(args).output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}
fn monitor_command(args: &crate::Args) -> io::Result<String> {
    let executable = quote(&env::current_exe()?.to_string_lossy());
    Ok(format!(
        "{executable} --compact -i {} -w {}{}{}",
        args.interval,
        args.window,
        if args.offline { " --offline" } else { "" },
        if args.remaining { " --left" } else { "" }
    ))
}
pub fn available() -> bool {
    Command::new("tmux").arg("-V").output().is_ok()
}

pub fn inside() -> io::Result<()> {
    let pane = env::var("TMUX_PANE").map_err(io::Error::other)?;
    let cwd = env::current_dir()?.to_string_lossy().to_string();
    let shell = tmux(&[
        "split-window",
        "-h",
        "-p",
        "40",
        "-t",
        &pane,
        "-c",
        &cwd,
        "-P",
        "-F",
        "#{pane_id}",
    ])?;
    tmux(&["swap-pane", "-s", &pane, "-t", &shell])?;
    // The monitor moves to the right, with a second work area below it.
    tmux(&["split-window", "-v", "-p", "25", "-t", &pane, "-c", &cwd])?;
    let session = tmux(&["display-message", "-p", "-t", &pane, "#{session_id}"])?;
    tmux(&["set-option", "-t", &session, "mouse", "on"])?;
    tmux(&["select-pane", "-t", &shell])?;
    Ok(())
}
pub fn outside(args: &crate::Args) -> io::Result<()> {
    if !available() {
        return Err(io::Error::other("tmux is required for docking"));
    }
    let session = format!("usage-{}", std::process::id());
    let cwd = env::current_dir()?.to_string_lossy().to_string();
    tmux(&[
        "new-session",
        "-d",
        "-s",
        &session,
        "-c",
        &cwd,
        "-x",
        "160",
        "-y",
        "50",
    ])?;
    let result = (|| {
        let work = tmux(&["display-message", "-p", "-t", &session, "#{pane_id}"])?;
        let monitor = tmux(&[
            "split-window",
            "-h",
            "-p",
            "40",
            "-t",
            &work,
            "-c",
            &cwd,
            "-P",
            "-F",
            "#{pane_id}",
            &monitor_command(args)?,
        ])?;
        tmux(&["split-window", "-v", "-p", "25", "-t", &monitor, "-c", &cwd])?;
        tmux(&["set-option", "-t", &session, "mouse", "on"])?;
        tmux(&["select-pane", "-t", &work])?;
        Ok::<_, io::Error>(())
    })();
    if let Err(error) = result {
        let _ = tmux(&["kill-session", "-t", &session]);
        return Err(error);
    }
    let error = Command::new("tmux")
        .args(["attach-session", "-t", &session])
        .exec();
    Err(error)
}
pub fn zoom() -> io::Result<()> {
    if env::var_os("TMUX").is_none() {
        return Err(io::Error::other("Use d to dock first"));
    }
    tmux(&["resize-pane", "-Z"])?;
    Ok(())
}
pub fn in_tmux() -> bool {
    env::var_os("TMUX").is_some()
}

#[cfg(test)]
mod tests {
    #[test]
    fn shell_arguments_are_quoted() {
        assert_eq!(super::quote("/path/a'b"), "'/path/a'\\''b'");
    }
}
