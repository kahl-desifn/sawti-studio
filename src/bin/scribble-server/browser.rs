//! Opening the web UI in the user's browser on startup.

/// Hand the URL to the platform's default browser.
///
/// Failure is not fatal: a headless box or a locked-down desktop still gets a
/// working server, it just has to open the URL by hand.
pub fn open(url: &str) {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("cmd");
        // `start` treats its first argument as a window title, so pass an empty one.
        command.args(["/C", "start", "", url]);
        command
    };

    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(url);
        command
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        command
    };

    if let Err(err) = command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        tracing::warn!(%err, %url, "could not open a browser; open the URL by hand");
    }
}

/// The URL the UI is served from, given the bind address.
pub fn ui_url(host: &str, port: u16) -> String {
    let host = match host {
        "0.0.0.0" | "::" | "[::]" => "127.0.0.1",
        other => other,
    };

    format!("http://{host}:{port}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_binds_are_opened_on_loopback() {
        assert_eq!(ui_url("0.0.0.0", 8080), "http://127.0.0.1:8080");
        assert_eq!(ui_url("127.0.0.1", 9000), "http://127.0.0.1:9000");
        assert_eq!(ui_url("localhost", 1234), "http://localhost:1234");
    }
}
