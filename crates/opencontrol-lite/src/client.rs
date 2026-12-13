use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

use opencontrol_common::{
    AlertConfig, AppAggregate, AppRule, BinaryDetail, BinaryInfo, ControlActionResult, OpenFilesResponse,
    DiskSample, HealthStatus, LiveSnapshot, NetIfSample, PerDeviceConfig, SecurityEvent,
    SystemSample, TimelinePin,
};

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
        let body = self.request_json("GET", "/api/v1/live", None)?;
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
        let body = self.request_json("GET", &path, None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode system history: {e}"))
    }

    pub fn get_health(&mut self) -> Result<HealthStatus, String> {
        let body = self.request_json("GET", "/api/v1/health", None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode health: {e}"))
    }

    pub fn get_binaries(&mut self, limit: usize) -> Result<Vec<BinaryInfo>, String> {
        let path = format!("/api/v1/binaries?limit={limit}");
        let body = self.request_json("GET", &path, None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode binaries: {e}"))
    }

    pub fn get_events(&mut self, limit: usize) -> Result<Vec<SecurityEvent>, String> {
        let path = format!("/api/v1/events?limit={limit}");
        let body = self.request_json("GET", &path, None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode events: {e}"))
    }

    pub fn get_rules(&mut self) -> Result<Vec<AppRule>, String> {
        let body = self.request_json("GET", "/api/v1/rules", None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode rules: {e}"))
    }

    pub fn get_alert_config(&mut self) -> Result<AlertConfig, String> {
        let body = self.request_json("GET", "/api/v1/alerts/config", None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode alert config: {e}"))
    }

    pub fn put_alert_config(&mut self, cfg: &AlertConfig) -> Result<AlertConfig, String> {
        let payload = serde_json::to_string(cfg).map_err(|e| e.to_string())?;
        let body = self.request_json("PUT", "/api/v1/alerts/config", Some(&payload))?;
        serde_json::from_str(&body).map_err(|e| format!("decode alert config: {e}"))
    }

    pub fn get_per_device_config(&mut self) -> Result<PerDeviceConfig, String> {
        let body = self.request_json("GET", "/api/v1/settings/per-device-metrics", None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode per-device config: {e}"))
    }

    pub fn put_per_device_config(
        &mut self,
        cfg: &PerDeviceConfig,
    ) -> Result<PerDeviceConfig, String> {
        let payload = serde_json::to_string(cfg).map_err(|e| e.to_string())?;
        let body =
            self.request_json("PUT", "/api/v1/settings/per-device-metrics", Some(&payload))?;
        serde_json::from_str(&body).map_err(|e| format!("decode per-device config: {e}"))
    }

    pub fn control_kill(&mut self, binary_id: i64) -> Result<ControlActionResult, String> {
        let payload = serde_json::json!({ "binary_id": binary_id }).to_string();
        let body = self.request_json("POST", "/api/v1/controls/kill", Some(&payload))?;
        serde_json::from_str(&body).map_err(|e| format!("decode kill result: {e}"))
    }

    pub fn control_disable(
        &mut self,
        binary_id: i64,
        disabled: bool,
    ) -> Result<ControlActionResult, String> {
        let payload =
            serde_json::json!({ "binary_id": binary_id, "disabled": disabled }).to_string();
        let body = self.request_json("POST", "/api/v1/controls/disable", Some(&payload))?;
        serde_json::from_str(&body).map_err(|e| format!("decode disable result: {e}"))
    }

    pub fn control_network(
        &mut self,
        binary_id: i64,
        blocked: bool,
    ) -> Result<ControlActionResult, String> {
        let payload =
            serde_json::json!({ "binary_id": binary_id, "blocked": blocked }).to_string();
        let body = self.request_json("POST", "/api/v1/controls/network", Some(&payload))?;
        serde_json::from_str(&body).map_err(|e| format!("decode network result: {e}"))
    }

    pub fn control_priority(
        &mut self,
        binary_id: i64,
        priority: &str,
    ) -> Result<ControlActionResult, String> {
        let payload =
            serde_json::json!({ "binary_id": binary_id, "priority": priority }).to_string();
        let body = self.request_json("POST", "/api/v1/controls/priority", Some(&payload))?;
        serde_json::from_str(&body).map_err(|e| format!("decode priority result: {e}"))
    }

    pub fn create_pin(&mut self, label: &str, note: &str) -> Result<TimelinePin, String> {
        let payload = serde_json::json!({ "label": label, "note": note }).to_string();
        let body = self.request_json("POST", "/api/v1/pins", Some(&payload))?;
        serde_json::from_str(&body).map_err(|e| format!("decode pin: {e}"))
    }

    pub fn get_binary_detail(&mut self, id: i64) -> Result<BinaryDetail, String> {
        let path = format!("/api/v1/binaries/{id}");
        let body = self.request_json("GET", &path, None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode binary detail: {e}"))
    }

    pub fn get_binary_open_files(&mut self, id: i64) -> Result<OpenFilesResponse, String> {
        let path = format!("/api/v1/binaries/{id}/files?limit=2000");
        let body = self.request_json("GET", &path, None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode open files: {e}"))
    }

    pub fn get_binary_icon_png(&mut self, id: i64) -> Result<Vec<u8>, String> {
        let path = format!("/api/v1/binaries/{id}/icon");
        self.request_bytes("GET", &path, None)
    }

    pub fn get_pins(&mut self, from_ms: i64, to_ms: i64) -> Result<Vec<TimelinePin>, String> {
        let path = format!("/api/v1/pins?from_ms={from_ms}&to_ms={to_ms}");
        let body = self.request_json("GET", &path, None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode pins: {e}"))
    }

    pub fn get_history_apps(
        &mut self,
        from_ms: i64,
        to_ms: i64,
        sort: &str,
        disk_id: Option<&str>,
        if_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AppAggregate>, String> {
        let mut path = format!(
            "/api/v1/history/apps?from_ms={from_ms}&to_ms={to_ms}&sort={sort}&limit={limit}"
        );
        if let Some(d) = disk_id {
            path.push_str("&disk_id=");
            path.push_str(&url_encode_param(d));
        }
        if let Some(i) = if_id {
            path.push_str("&if_id=");
            path.push_str(&url_encode_param(i));
        }
        let body = self.request_json("GET", &path, None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode history apps: {e}"))
    }

    pub fn get_disk_history(
        &mut self,
        from_ms: i64,
        to_ms: i64,
        disk_id: Option<&str>,
        max_points: usize,
    ) -> Result<Vec<DiskSample>, String> {
        let mut path = format!(
            "/api/v1/history/disks?from_ms={from_ms}&to_ms={to_ms}&max_points={max_points}"
        );
        if let Some(d) = disk_id {
            path.push_str("&disk_id=");
            path.push_str(&url_encode_param(d));
        }
        let body = self.request_json("GET", &path, None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode disk history: {e}"))
    }

    pub fn get_net_if_history(
        &mut self,
        from_ms: i64,
        to_ms: i64,
        if_id: Option<&str>,
        max_points: usize,
    ) -> Result<Vec<NetIfSample>, String> {
        let mut path = format!(
            "/api/v1/history/network-interfaces?from_ms={from_ms}&to_ms={to_ms}&max_points={max_points}"
        );
        if let Some(i) = if_id {
            path.push_str("&if_id=");
            path.push_str(&url_encode_param(i));
        }
        let body = self.request_json("GET", &path, None)?;
        serde_json::from_str(&body).map_err(|e| format!("decode net history: {e}"))
    }

    fn request_json(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> Result<String, String> {
        let bytes = self.request_bytes(method, path, body)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn request_bytes(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        let (status, resp) = self.http_request_bytes(method, path, body)?;
        if status == 401 {
            std::thread::sleep(Duration::from_millis(150));
            self.reload_token();
            let (retry_status, retry_body) = self.http_request_bytes(method, path, body)?;
            if !(200..300).contains(&retry_status) {
                return Err(format!(
                    "HTTP {retry_status}: {}",
                    String::from_utf8_lossy(&retry_body)
                ));
            }
            return Ok(retry_body);
        }
        if !(200..300).contains(&status) {
            return Err(format!(
                "HTTP {status}: {}",
                String::from_utf8_lossy(&resp)
            ));
        }
        Ok(resp)
    }

    fn http_request_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> Result<(u16, Vec<u8>), String> {
        let mut stream = TcpStream::connect(&self.addr).map_err(|e| format!("connect: {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

        let auth_header = self
            .token
            .as_deref()
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();

        let (body_headers, body_str) = match body {
            Some(b) => (
                format!(
                    "Content-Type: application/json\r\nContent-Length: {}\r\n",
                    b.len()
                ),
                b,
            ),
            None => (String::new(), ""),
        };

        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\n{auth_header}{body_headers}Connection: close\r\n\r\n{body_str}",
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
        let decoded = if is_chunked {
            decode_chunked_bytes(body_bytes)?
        } else {
            body_bytes.to_vec()
        };

        Ok((status, decoded))
    }
}

fn url_encode_param(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn decode_chunked_bytes(mut input: &[u8]) -> Result<Vec<u8>, String> {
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
    Ok(out)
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
