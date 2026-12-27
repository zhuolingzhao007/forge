use forge_application::Forge;
use forge_nsh::NshBridge;
use forge_protocol::app::CommandEnvelope;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Clone)]
pub struct HostServer {
    bridge: NshBridge,
    token: String,
}

impl HostServer {
    pub fn new(forge: &Forge, token: impl Into<String>) -> Self {
        Self { bridge: NshBridge::new(forge), token: token.into() }
    }

    pub async fn serve(self, listener: TcpListener) {
        let state = Arc::new(self);
        loop {
            match listener.accept().await {
                Ok((stream, _addr)) => {
                    let state = state.clone();
                    tokio::spawn(async move {
                        if let Err(err) = handle_connection(stream, state).await {
                            eprintln!("[forge-host] connection error: {err}");
                        }
                    });
                }
                Err(err) => {
                    eprintln!("[forge-host] accept error: {err}");
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    }

    async fn route(&self, method: &str, target: &str, headers: &HashMap<String, String>, body: &str) -> (u16, String) {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if !self.token.is_empty() {
            let auth = headers.get("authorization").map(|s| s.as_str()).unwrap_or("");
            if auth.to_ascii_lowercase() != format!("bearer {}", self.token).to_ascii_lowercase() {
                return (401, json!({"error": "unauthorized"}).to_string());
            }
        }
        let params: HashMap<&str, &str> = query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .collect();
        match (method, path) {
            ("GET", "/health") => (200, json!({"ok": true}).to_string()),
            ("GET", "/snapshot") => match self.bridge.snapshot(50) {
                Ok(snapshot) => (200, serde_json::to_string(&snapshot).unwrap_or_default()),
                Err(err) => (500, json!({"error": err}).to_string()),
            },
            ("GET", "/events") => {
                let cursor: i64 = params.get("cursor").and_then(|v| v.parse().ok()).unwrap_or(0);
                let limit: usize = params.get("limit").and_then(|v| v.parse().ok()).unwrap_or(100).min(500);
                match self.bridge.events_since(cursor, limit) {
                    Ok(events) => (200, serde_json::to_string(&events).unwrap_or_default()),
                    Err(err) => (500, json!({"error": err}).to_string()),
                }
            }
            ("POST", "/command") => match serde_json::from_str::<CommandEnvelope>(body) {
                Ok(envelope) => {
                    let receipt = self.bridge.dispatch(envelope).await;
                    let status = if receipt.accepted { 200 } else { 400 };
                    (status, serde_json::to_string(&receipt).unwrap_or_default())
                }
                Err(err) => (400, json!({"error": format!("invalid command: {err}")}).to_string()),
            },
            _ => (404, json!({"error": "not found"}).to_string()),
        }
    }
}

async fn handle_connection(mut stream: TcpStream, state: Arc<HostServer>) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 64 * 1024 {
            return Ok(());
        }
    }
    let header_text = String::from_utf8_lossy(&buf[..header_end - 4]).into_owned();
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_length: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if content_length > 2 * 1024 * 1024 {
        return Ok(());
    }
    let mut body_bytes = buf[header_end..].to_vec();
    while body_bytes.len() < content_length {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body_bytes.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&body_bytes[..content_length.min(body_bytes.len())]).into_owned();
    let (status, response_body) = state.route(method, &target, &headers, &body).await;
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
        response_body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    async fn request(addr: std::net::SocketAddr, method: &str, path: &str, token: Option<&str>, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        stream.read_to_end(&mut out).await.unwrap();
        let text = String::from_utf8_lossy(&out).into_owned();
        let status = text.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
        (status, body)
    }

    #[tokio::test]
    async fn host_requires_token_and_dispatches_command_with_consistent_snapshot() {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("forge-host-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        let forge = Forge::open(&dir).unwrap();
        let server = HostServer::new(&forge, "secret");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(server.serve(listener));

        let (status, _) = request(addr, "GET", "/health", None, "").await;
        assert_eq!(status, 401);
        let (status, body) = request(addr, "GET", "/health", Some("secret"), "").await;
        assert_eq!(status, 200);
        assert!(body.contains("ok"));

        let project_path = dir.join("proj");
        std::fs::create_dir_all(&project_path).unwrap();
        let command = json!({
            "commandId": "c1", "clientId": "test",
            "command": {"type": "open_project", "payload": {"path": project_path.to_string_lossy()}}
        });
        let (status, body) = request(addr, "POST", "/command", Some("secret"), &command.to_string()).await;
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("accepted"));
        let (status, body) = request(addr, "GET", "/snapshot", Some("secret"), "").await;
        assert_eq!(status, 200);
        assert!(body.contains("cursor"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
