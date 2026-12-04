use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

use opencontrol_common::{LiveSnapshot, SystemSample};

pub struct ServiceClient {
    addr: String,
    token: Option<String>,
}

impl ServiceClient {
    pub fn new(addr: impl Into<String>) -> Self {
        Self {
            addr: addr.into(),
            token: load_auth_token(),
        }
    }

    pub fn reload_token(&mut self) {
        self.token = load_auth_token();
    }

    pub fn get_live(&mut self) -> Result<LiveSnapshot, String> {
        let body = self.get_json("/api/v1/live")?;
        serde_json::from_str(&body).map_err(|e| format!("decode live snapshot: {e}"))
    }

    pub fn get_system_history(
        &mut self,
        from_ms: i64,
        to_ms: i64,
        max_points: usize,
    ) -> Result<Vec<SystemSample>, String> {
        let path = format!(
            "/api/v1/history/system?from_ms={from_ms}&to_ms={to_ms}&max_points={max_points}"
        );
        let body = self.get_json(&path)?;
        serde_json::from_str(&body).map_err(|e| format!("decode system history: {e}"))
    }

    fn get_json(&mut self, path: &str) -> Result<String, String> {
        let (status, body) = self.http_get(path)?;
        if status == 401 {
            self.reload_token();
            let (retry_status, retry_body) = self.http_get(path)?;
            if !(200..300).contains(&retry_status) {
                return Err(format!("HTTP {retry_status}: {retry_body}"));
            }
            return Ok(retry_body);
        }
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}: {body}"));
        }
        Ok(body)
    }

    fn http_get(&self, path: &str) -> Result<(u16, String), String> {
        let mut stream = TcpStream::connect(&self.addr).map_err(|e| format!("connect: {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

        let auth_header = self
            .token
            .as_deref()
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();

        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\n{auth_header}Connection: close\r\n\r\n",
            self.addr
        );
        stream
            .write_all(req.as_bytes())
            .map_err(|e| format!("write: {e}"))?;

        let mut raw = Vec::with_capacity(16 * 1024);
        stream
            .read_to_end(&mut raw)
            .map_err(|e| format!("read: {e}"))?;

        let split = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| "malformed HTTP response".to_string())?;
        let head = String::from_utf8_lossy(&raw[..split]);
        let body_bytes = &raw[split + 4..];

        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(|| "missing HTTP status".to_string())?;

        let is_chunked = head
            .lines()
            .any(|l| l.to_ascii_lowercase().contains("transfer-encoding: chunked"));
        let body = if is_chunked {
            decode_chunked(body_bytes)?
        } else {
            String::from_utf8_lossy(body_bytes).into_owned()
        };

        Ok((status, body))
    }
}

fn decode_chunked(mut input: &[u8]) -> Result<String, String> {
    let mut out = Vec::new();
    loop {
        let Some(crlf) = input.windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let len_str = std::str::from_utf8(&input[..crlf])
            .map_err(|e| e.to_string())?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let len = usize::from_str_radix(len_str, 16).map_err(|e| e.to_string())?;
        input = &input[crlf + 2..];
        if len == 0 || input.len() < len {
            break;
        }
        out.extend_from_slice(&input[..len]);
        input = &input[len..];
        if input.starts_with(b"\r\n") {
            input = &input[2..];
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn load_auth_token() -> Option<String> {
    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join("OpenControl").join("auth.token"));
    }
    if let Some(pd) = std::env::var_os("ProgramData") {
        candidates.push(PathBuf::from(pd).join("OpenControl").join("auth.token"));
    }
    for path in candidates {
        if let Ok(tok) = std::fs::read_to_string(path) {
            let trimmed = tok.trim().to_string();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}
