//! 极简 HTTP/1.1：一个服务端（线程/连接）+ 一个客户端。
//! 不引第三方 HTTP 库，保持零额外依赖、常驻开销最低。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

// ---------------------------------------------------------------------------
// 请求
// ---------------------------------------------------------------------------

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub body: String,
}

impl Request {
    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_str(&self.body).ok()
    }
    pub fn query_get(&self, key: &str) -> Option<String> {
        for kv in self.query.split('&') {
            if let Some((k, v)) = kv.split_once('=') {
                if k == key {
                    return Some(percent_decode(v));
                }
            }
        }
        None
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

// ---------------------------------------------------------------------------
// 回复
// ---------------------------------------------------------------------------

pub enum Reply {
    Json(u16, serde_json::Value),
    #[allow(dead_code)]
    Text(u16, String),
    Bytes(u16, &'static str, Vec<u8>),
    /// Server-Sent Events：由 handler 提供接收端，服务端持续把消息写出去。
    Sse(Receiver<String>),
}

pub type Handler = Arc<dyn Fn(&Request) -> Reply + Send + Sync>;

fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

pub fn serve(bind: &str, handler: Handler) -> std::io::Result<()> {
    let listener = TcpListener::bind(bind)?;
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let h = handler.clone();
        std::thread::spawn(move || handle_conn(stream, h));
    }
    Ok(())
}

fn handle_conn(mut stream: TcpStream, handler: Handler) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    // 读 header
    let mut buf: Vec<u8> = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let head_end;
    loop {
        match stream.read(&mut tmp) {
            Ok(0) => return,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if let Some(p) = find_subslice(&buf, b"\r\n\r\n") {
                    head_end = p + 4;
                    break;
                }
                if buf.len() > 64 * 1024 {
                    return;
                }
            }
            Err(_) => return,
        }
    }

    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let Some(first) = lines.next() else { return };
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();

    let mut content_len = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }

    // 读 body
    let mut body: Vec<u8> = buf[head_end..].to_vec();
    while body.len() < content_len {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&tmp[..n]),
            Err(_) => break,
        }
    }
    if body.len() > content_len && content_len > 0 {
        body.truncate(content_len);
    }

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target, String::new()),
    };

    let req = Request {
        method,
        path,
        query,
        body: String::from_utf8_lossy(&body).to_string(),
    };

    let reply = (handler)(&req);
    match reply {
        Reply::Json(code, v) => {
            let b = serde_json::to_vec(&v).unwrap_or_else(|_| b"{}".to_vec());
            write_plain(&mut stream, code, "application/json; charset=utf-8", &b);
        }
        Reply::Text(code, s) => {
            write_plain(&mut stream, code, "text/plain; charset=utf-8", s.as_bytes());
        }
        Reply::Bytes(code, ctype, b) => write_plain(&mut stream, code, ctype, &b),
        Reply::Sse(rx) => {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nX-Accel-Buffering: no\r\nConnection: close\r\n\r\n"
            );
            if stream.write_all(head.as_bytes()).is_err() {
                return;
            }
            let _ = stream.flush();
            loop {
                match rx.recv_timeout(Duration::from_secs(15)) {
                    Ok(msg) => {
                        let s = format!("data: {}\n\n", msg.replace('\n', " "));
                        if stream.write_all(s.as_bytes()).is_err() {
                            break;
                        }
                        let _ = stream.flush();
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        if stream.write_all(b": hb\n\n").is_err() {
                            break;
                        }
                        let _ = stream.flush();
                    }
                    Err(_) => break,
                }
            }
        }
    }
}

fn write_plain(stream: &mut TcpStream, code: u16, ctype: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store, no-cache, must-revalidate, max-age=0\r\nPragma: no-cache\r\nExpires: 0\r\nConnection: close\r\n\r\n",
        code,
        reason(code),
        ctype,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

// ---------------------------------------------------------------------------
// 客户端（agent / CLI 用）
// ---------------------------------------------------------------------------

/// 返回 (status_code, body)。错误为字符串（连接失败 / 超时 / 解析失败）。
pub fn request(method: &str, url: &str, body: Option<&str>, timeout: Duration) -> Result<(u16, String), String> {
    let (code, bytes) = request_bytes(method, url, body, timeout)?;
    Ok((code, String::from_utf8_lossy(&bytes).to_string()))
}

/// 与 request 相同，但直接返回原始响应字节（下载二进制资源用，避免 UTF-8 有损转换）。
pub fn request_bytes(method: &str, url: &str, body: Option<&str>, timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("只支持 http://：{url}"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let addr = hostport
        .to_socket_addrs()
        .map_err(|e| format!("解析地址失败 {hostport}: {e}"))?
        .next()
        .ok_or_else(|| format!("解析地址失败 {hostport}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("连接 {hostport} 失败: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        method,
        path,
        hostport,
        body_bytes.len()
    )
    .into_bytes();
    req.extend_from_slice(body_bytes);
    stream.write_all(&req).map_err(|e| format!("发送失败: {e}"))?;
    let _ = stream.flush();

    let mut resp: Vec<u8> = Vec::with_capacity(1024);
    let mut tmp = [0u8; 4096];
    loop {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => resp.extend_from_slice(&tmp[..n]),
            Err(_) if !resp.is_empty() => break,
            Err(e) => return Err(format!("读取响应失败: {e}")),
        }
    }
    let head_end = find_subslice(&resp, b"\r\n\r\n").ok_or("响应格式错误")? + 4;
    let head = String::from_utf8_lossy(&resp[..head_end]).to_string();
    let code: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    Ok((code, resp[head_end..].to_vec()))
}

pub fn request_json(method: &str, url: &str, body: Option<&serde_json::Value>, timeout: Duration) -> Result<(u16, serde_json::Value), String> {
    let s = body.map(|b| b.to_string());
    let (code, text) = request(method, url, s.as_deref(), timeout)?;
    let v = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    Ok((code, v))
}
