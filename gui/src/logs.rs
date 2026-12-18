//! Hält eine Event-Socket-Verbindung mit «log <level>» offen und verteilt die Zeilen.

use std::{collections::VecDeque, sync::Arc, time::Duration};

use tokio::sync::{broadcast, Mutex};

use crate::{config::Config, esl::Connection};

const BUFFER_LINES: usize = 1000;

pub struct LogHub {
    pub tx: broadcast::Sender<String>,
    buffer: Mutex<VecDeque<String>>,
}

impl LogHub {
    pub fn new() -> Arc<Self> {
        let (tx, _) = broadcast::channel(512);
        Arc::new(Self {
            tx,
            buffer: Mutex::new(VecDeque::with_capacity(BUFFER_LINES)),
        })
    }

    pub async fn recent(&self, limit: usize) -> Vec<String> {
        let buf = self.buffer.lock().await;
        let skip = buf.len().saturating_sub(limit);
        buf.iter().skip(skip).cloned().collect()
    }

    async fn push(&self, line: String) {
        {
            let mut buf = self.buffer.lock().await;
            if buf.len() >= BUFFER_LINES {
                buf.pop_front();
            }
            buf.push_back(line.clone());
        }
        let _ = self.tx.send(line);
    }

    pub fn spawn(self: &Arc<Self>, cfg: Config) {
        let hub = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                match hub.run(&cfg).await {
                    Ok(()) => {}
                    Err(e) => tracing::warn!("Log-Verbindung: {e}"),
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
    }

    async fn run(&self, cfg: &Config) -> Result<(), crate::esl::EslError> {
        let mut conn = Connection::connect(&cfg.esl_addr, &cfg.esl_password).await?;
        conn.send(&format!("log {}", cfg.log_level)).await?;
        self.push(format!(
            "--- Verbindung zu FreeSWITCH hergestellt (Loglevel {}) ---",
            cfg.log_level
        ))
        .await;
        loop {
            let msg = conn.read_message().await?;
            if msg.content_type() != "log/data" {
                continue;
            }
            for line in msg.body.lines() {
                let clean = strip_ansi(line.trim_end());
                if !clean.is_empty() {
                    self.push(clean).await;
                }
            }
        }
    }
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c2 in chars.by_ref() {
                    if c2.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::strip_ansi;

    #[test]
    fn removes_color_codes() {
        assert_eq!(strip_ansi("\u{1b}[32mOK\u{1b}[0m"), "OK");
    }
}
