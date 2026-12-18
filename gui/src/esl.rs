//! Minimaler Client für den FreeSWITCH Event Socket (inbound).

use std::{collections::HashMap, fmt, time::Duration};

use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{
        tcp::{OwnedReadHalf, OwnedWriteHalf},
        TcpStream,
    },
    time::timeout,
};

const IO_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub enum EslError {
    Io(std::io::Error),
    Timeout,
    Auth,
    Protocol(String),
    Disconnected,
}

impl fmt::Display for EslError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EslError::Io(e) => write!(f, "Verbindung zu FreeSWITCH fehlgeschlagen: {e}"),
            EslError::Timeout => write!(f, "FreeSWITCH antwortet nicht"),
            EslError::Auth => write!(
                f,
                "Anmeldung am Event Socket abgelehnt (ESL_PASSWORD prüfen)"
            ),
            EslError::Protocol(m) => write!(f, "Unerwartete Antwort von FreeSWITCH: {m}"),
            EslError::Disconnected => write!(f, "FreeSWITCH hat die Verbindung getrennt"),
        }
    }
}

impl From<std::io::Error> for EslError {
    fn from(e: std::io::Error) -> Self {
        EslError::Io(e)
    }
}

pub struct Message {
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl Message {
    pub fn content_type(&self) -> &str {
        self.headers
            .get("Content-Type")
            .map(String::as_str)
            .unwrap_or("")
    }
}

pub struct Connection {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

impl Connection {
    pub async fn connect(addr: &str, password: &str) -> Result<Self, EslError> {
        let stream = timeout(IO_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| EslError::Timeout)??;
        stream.set_nodelay(true)?;
        let (r, w) = stream.into_split();
        let mut conn = Self {
            reader: BufReader::new(r),
            writer: w,
        };

        let greeting = conn.read_message_timeout().await?;
        if greeting.content_type() != "auth/request" {
            return Err(EslError::Protocol(greeting.content_type().to_string()));
        }
        conn.send(&format!("auth {password}")).await?;
        let reply = conn.read_message_timeout().await?;
        let text = reply.headers.get("Reply-Text").cloned().unwrap_or_default();
        if !text.starts_with("+OK") {
            return Err(EslError::Auth);
        }
        Ok(conn)
    }

    pub async fn send(&mut self, cmd: &str) -> Result<(), EslError> {
        if cmd.contains('\n') || cmd.contains('\r') {
            return Err(EslError::Protocol(
                "Befehl enthält einen Zeilenumbruch".into(),
            ));
        }
        self.writer
            .write_all(format!("{cmd}\n\n").as_bytes())
            .await?;
        Ok(())
    }

    async fn read_message_timeout(&mut self) -> Result<Message, EslError> {
        timeout(IO_TIMEOUT, self.read_message())
            .await
            .map_err(|_| EslError::Timeout)?
    }

    /// Liest eine Nachricht (Header bis Leerzeile, danach Content-Length Bytes).
    pub async fn read_message(&mut self) -> Result<Message, EslError> {
        let mut headers = HashMap::new();
        let mut line = String::new();
        loop {
            line.clear();
            let n = self.reader.read_line(&mut line).await?;
            if n == 0 {
                return Err(EslError::Disconnected);
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                if headers.is_empty() {
                    continue;
                }
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                headers.insert(k.trim().to_string(), v.trim().to_string());
            }
        }

        let mut body = String::new();
        if let Some(len) = headers
            .get("Content-Length")
            .and_then(|v| v.parse::<usize>().ok())
        {
            if len > MAX_BODY {
                return Err(EslError::Protocol("Antwort zu gross".into()));
            }
            let mut buf = vec![0u8; len];
            self.reader.read_exact(&mut buf).await?;
            body = String::from_utf8_lossy(&buf).into_owned();
        }

        let msg = Message { headers, body };
        if msg.content_type() == "text/disconnect-notice" {
            return Err(EslError::Disconnected);
        }
        Ok(msg)
    }

    /// Führt einen API-Befehl aus und liefert die Antwort als Text.
    pub async fn api(&mut self, cmd: &str) -> Result<String, EslError> {
        self.send(&format!("api {cmd}")).await?;
        loop {
            let msg = self.read_message_timeout().await?;
            if msg.content_type() == "api/response" {
                return Ok(msg.body);
            }
        }
    }
}

/// Einzelner API-Aufruf mit eigener Verbindung.
pub async fn api(addr: &str, password: &str, cmd: &str) -> Result<String, EslError> {
    let mut conn = Connection::connect(addr, password).await?;
    conn.api(cmd).await
}

/// Mehrere API-Aufrufe über eine Verbindung.
pub async fn api_many(addr: &str, password: &str, cmds: &[&str]) -> Result<Vec<String>, EslError> {
    let mut conn = Connection::connect(addr, password).await?;
    let mut out = Vec::with_capacity(cmds.len());
    for cmd in cmds {
        out.push(conn.api(cmd).await?);
    }
    Ok(out)
}
