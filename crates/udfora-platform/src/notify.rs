use crate::{PlatformError, Result};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Desktop services sometimes stop responding. Neither a notification nor an
/// association lookup should keep an on-demand conversion running indefinitely.
pub(crate) fn desktop_query(command: Command) -> Option<String> {
    desktop_call(command, Duration::from_secs(3), None)
}

pub(crate) fn desktop_call(
    mut command: Command,
    timeout: Duration,
    dismissed: Option<i32>,
) -> Option<String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // A launcher may exit successfully while another process still holds its
    // stdout. Bound both the process lifetime and the wait for EOF.
    let deadline = Instant::now() + timeout;
    let stdout = child.stdout.take()?;
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    if std::thread::Builder::new()
        .spawn(move || {
            let mut output = String::new();
            if stdout.take(4097).read_to_string(&mut output).is_ok() && output.len() <= 4096 {
                let _ = sender.send(output.trim().to_owned());
            }
        })
        .is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    loop {
        match child.try_wait() {
            Ok(Some(status))
                if status.success() || (dismissed.is_some() && status.code() == dismissed) =>
            {
                break;
            }
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
}

/// Shows a desktop notification with the tool each desktop already ships.
///
/// Callers must not put document text or file paths in the message: desktops keep a history of
/// notifications and may show them on the lock screen.
pub fn notify(title: &str, body: &str) -> Result<()> {
    notification_command(title, body)
        .and_then(desktop_query)
        .map(|_| ())
        .ok_or(PlatformError::NotificationUnavailable)
}

/// Final result only. When the desktop has no notification server, a short
/// dialog keeps a refused conversion from looking like a successful one.
pub fn notify_result(title: &str, body: &str) -> Result<()> {
    if notify(title, body).is_ok() {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
    {
        let timeout = Duration::from_secs(17);
        let mut zenity = Command::new("/usr/bin/zenity");
        zenity.args([
            "--info",
            "--no-markup",
            "--timeout=15",
            "--title",
            title,
            "--text",
            body,
        ]);
        // Zenity returns 5 if the user leaves the result visible for all 15 seconds.
        if desktop_call(zenity, timeout, Some(5)).is_some() {
            return Ok(());
        }
        let mut kdialog = Command::new("/usr/bin/kdialog");
        kdialog.args([
            "--title",
            title,
            "--passivepopup",
            &crate::escape::xml_text(body),
            "15",
        ]);
        if desktop_call(kdialog, timeout, None).is_some() {
            return Ok(());
        }
    }
    Err(PlatformError::NotificationUnavailable)
}

#[cfg(target_os = "macos")]
fn notification_command(title: &str, body: &str) -> Option<std::process::Command> {
    let mut command = std::process::Command::new("/usr/bin/osascript");
    // The texts travel as arguments, never as script source.
    command
        .args(["-e", "on run argv"])
        .args([
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
        ])
        .args(["-e", "end run", title, body]);
    Some(command)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn notification_command(title: &str, body: &str) -> Option<std::process::Command> {
    let mut command = std::process::Command::new("notify-send");
    // The body is parsed as markup by most notification servers.
    command
        .args(["--app-name=Udfora", "--", title])
        .arg(crate::escape::xml_text(body));
    Some(command)
}

#[cfg(not(unix))]
fn notification_command(_title: &str, _body: &str) -> Option<std::process::Command> {
    None
}
