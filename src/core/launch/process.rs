//! Running the game process and streaming its output.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::sync::oneshot;

use crate::core::error::{LauncherError, Result};

/// Turns log4j XML events (emitted when a logging config is used) into
/// readable lines; passes other lines through.
#[derive(Default)]
pub struct LogParser {
    event: Option<PendingEvent>,
    /// Collecting a multi-line CDATA section.
    cdata: Option<String>,
}

#[derive(Default)]
struct PendingEvent {
    level: String,
    thread: String,
    logger: String,
    message: String,
    throwable: String,
    in_throwable: bool,
}

fn attr(line: &str, name: &str) -> String {
    let key = format!("{name}=\"");
    line.find(&key)
        .and_then(|i| {
            let rest = &line[i + key.len()..];
            rest.find('"').map(|end| rest[..end].to_string())
        })
        .map(|s| unescape(&s))
        .unwrap_or_default()
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

impl LogParser {
    /// Feeds one raw line; returns the lines to show.
    pub fn feed(&mut self, line: &str) -> Vec<String> {
        // Inside a CDATA block that spans lines.
        if let Some(buf) = self.cdata.as_mut() {
            if let Some(end) = line.find("]]>") {
                buf.push('\n');
                buf.push_str(&line[..end]);
                let text = self.cdata.take().unwrap_or_default();
                self.store_text(text);
            } else {
                buf.push('\n');
                buf.push_str(line);
            }
            return Vec::new();
        }

        let trimmed = line.trim();
        if trimmed.starts_with("<log4j:Event") {
            self.event = Some(PendingEvent {
                level: attr(trimmed, "level"),
                thread: attr(trimmed, "thread"),
                logger: attr(trimmed, "logger"),
                ..Default::default()
            });
            return Vec::new();
        }
        if self.event.is_none() {
            return vec![line.to_string()];
        }
        if trimmed.starts_with("</log4j:Event>") {
            return self.finish_event();
        }
        if trimmed.starts_with("<log4j:Throwable>") {
            if let Some(e) = self.event.as_mut() {
                e.in_throwable = true;
            }
        } else if trimmed.starts_with("<log4j:Message>")
            && let Some(e) = self.event.as_mut()
        {
            e.in_throwable = false;
        }
        if let Some(start) = trimmed.find("<![CDATA[") {
            let rest = &trimmed[start + 9..];
            match rest.find("]]>") {
                Some(end) => self.store_text(rest[..end].to_string()),
                None => self.cdata = Some(rest.to_string()),
            }
        }
        Vec::new()
    }

    fn store_text(&mut self, text: String) {
        if let Some(e) = self.event.as_mut() {
            if e.in_throwable {
                e.throwable = text;
            } else {
                e.message = text;
            }
        }
    }

    fn finish_event(&mut self) -> Vec<String> {
        let Some(e) = self.event.take() else {
            return Vec::new();
        };
        let _ = &e.logger;
        let mut out: Vec<String> = e
            .message
            .lines()
            .map(|l| format!("[{}/{}]: {l}", e.thread, e.level))
            .collect();
        if out.is_empty() {
            out.push(format!("[{}/{}]:", e.thread, e.level));
        }
        out.extend(e.throwable.lines().map(str::to_string));
        out
    }
}

/// Spawns the game. Output lines go to `on_line`; resolves with the exit code.
/// Sending on `kill` (or dropping its sender) stops the game.
pub async fn run(
    java: &Path,
    args: &[String],
    cwd: &Path,
    on_line: impl Fn(String) + Send + Sync + Clone + 'static,
    on_started: impl FnOnce(),
    kill: oneshot::Receiver<()>,
) -> Result<Option<i32>> {
    let mut cmd = tokio::process::Command::new(java);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().map_err(|e| {
        LauncherError::io(crate::tr!("запуск {}", "starting {}", java.display()), e)
    })?;
    on_started();

    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(tokio::spawn(pump(stdout, on_line.clone())));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(tokio::spawn(pump(stderr, on_line.clone())));
    }

    let status = tokio::select! {
        status = child.wait() => status,
        _ = kill => {
            kill_tree(&mut child).await;
            child.wait().await
        }
    }
    .map_err(|e| {
        LauncherError::io(
            crate::core::i18n::t("ожидание процесса игры", "waiting for the game process"),
            e,
        )
    })?;

    // A grandchild (e.g. the real JVM behind Oracle's `javapath` stub) may keep
    // the pipes open; do not hang on them forever.
    let drain = futures::future::join_all(readers.iter_mut());
    if tokio::time::timeout(Duration::from_secs(3), drain)
        .await
        .is_err()
    {
        for reader in &readers {
            reader.abort();
        }
    }
    Ok(exit_code(&status))
}

/// The exit code; on Unix a process killed by a signal (a JVM crash, the
/// OOM killer) has none, so report it the way shells do: 128 + signal.
fn exit_code(status: &std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Some(128 + signal);
        }
    }
    status.code()
}

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Kills the process together with its children.
async fn kill_tree(child: &mut tokio::process::Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let _ = tokio::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    let _ = child.kill().await;
}

async fn pump(stream: impl AsyncRead + Unpin, on_line: impl Fn(String)) {
    let mut reader = BufReader::new(stream);
    let mut parser = LogParser::default();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = decode_line(&buf);
                let line = line.trim_end_matches(['\r', '\n']);
                for out in parser.feed(line) {
                    on_line(out);
                }
            }
        }
    }
}

/// UTF-8 when valid; otherwise Windows-1251, the code page old Java logging
/// (`java.util.logging`) uses on Russian Windows regardless of our flags.
pub fn decode_line(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    bytes
        .iter()
        .map(|&b| match b {
            0x00..=0x7F => b as char,
            0xC0..=0xFF => char::from_u32(0x0410 + u32::from(b - 0xC0)).unwrap_or('\u{FFFD}'),
            0xA8 => 'Ё',
            0xB8 => 'ё',
            0xB9 => '№',
            0xA0 => '\u{00A0}',
            0xAB => '«',
            0xBB => '»',
            0x96 => '–',
            0x97 => '—',
            _ => '\u{FFFD}',
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_and_cp1251() {
        assert_eq!(decode_line("Привет".as_bytes()), "Привет");
        // "дек 15" in Windows-1251.
        assert_eq!(decode_line(&[0xE4, 0xE5, 0xEA, b' ', b'1', b'5']), "дек 15");
        assert_eq!(decode_line(&[0xA8, 0xB8]), "Ёё");
    }

    #[test]
    fn plain_lines_pass_through() {
        let mut p = LogParser::default();
        assert_eq!(p.feed("hello"), vec!["hello"]);
    }

    #[test]
    fn xml_events_are_formatted() {
        let mut p = LogParser::default();
        let lines = [
            r#"<log4j:Event logger="net.minecraft.client.Minecraft" timestamp="1" level="INFO" thread="Render thread">"#,
            r#"  <log4j:Message><![CDATA[Setting user: Steve]]></log4j:Message>"#,
            r#"</log4j:Event>"#,
        ];
        let mut out = Vec::new();
        for l in lines {
            out.extend(p.feed(l));
        }
        assert_eq!(out, vec!["[Render thread/INFO]: Setting user: Steve"]);
    }

    #[test]
    fn multiline_cdata_and_throwable() {
        let mut p = LogParser::default();
        let lines = [
            r#"<log4j:Event logger="x" timestamp="1" level="ERROR" thread="main">"#,
            r#"  <log4j:Message><![CDATA[first"#,
            r#"second]]></log4j:Message>"#,
            r#"  <log4j:Throwable><![CDATA[java.lang.RuntimeException: boom"#,
            r#"	at Foo.bar]]></log4j:Throwable>"#,
            r#"</log4j:Event>"#,
        ];
        let mut out = Vec::new();
        for l in lines {
            out.extend(p.feed(l));
        }
        assert_eq!(
            out,
            vec![
                "[main/ERROR]: first",
                "[main/ERROR]: second",
                "java.lang.RuntimeException: boom",
                "\tat Foo.bar",
            ]
        );
    }
}
