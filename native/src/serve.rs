//! Local server for the browser frontend.
//!
//! `x68k --serve` listens on 127.0.0.1:8068 and serves `web/`, `media/` and
//! the license documents from the source tree. Disks named on the command line
//! are offered at `/cli/`.

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8068;

pub fn parse_listen(value: Option<&str>) -> Result<(String, u16), String> {
    let Some(value) = value else {
        return Ok((DEFAULT_HOST.into(), DEFAULT_PORT));
    };
    if let Ok(port) = value.parse::<u16>() {
        if port == 0 {
            return Err("--serve port must be 1-65535".into());
        }
        return Ok((DEFAULT_HOST.into(), port));
    }
    if value.parse::<Ipv4Addr>().is_ok() || value == "localhost" {
        return Ok((value.into(), DEFAULT_PORT));
    }
    let (host, port) = value.rsplit_once(':').ok_or("--serve expects a port, host, or host:port")?;
    if host.is_empty() {
        return Err("--serve host is empty".into());
    }
    let port: u16 = port.parse().map_err(|_| "--serve port must be 1-65535")?;
    if port == 0 {
        return Err("--serve port must be 1-65535".into());
    }
    Ok((host.into(), port))
}

pub fn looks_like_listen(value: &str) -> bool {
    if value.starts_with('-') {
        return false;
    }
    value.parse::<u16>().is_ok()
        || value.parse::<Ipv4Addr>().is_ok()
        || value == "localhost"
        || value.rsplit_once(':').is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok())
}

pub fn run(host: &str, port: u16, disks: Vec<PathBuf>, media: Option<PathBuf>) -> Result<(), String> {
    let root = site_root()?;
    let media = Arc::new(media.unwrap_or_else(|| root.join("media")));
    let disks = Arc::new(disks);
    let listener = TcpListener::bind((host, port)).map_err(|e| format!("{host}:{port}: {e}"))?;
    let shown = if host == DEFAULT_HOST { "localhost" } else { host };
    println!("http://{shown}:{port}/");
    for conn in listener.incoming() {
        let stream = conn.map_err(|e| e.to_string())?;
        let root = root.clone();
        let media = media.clone();
        let disks = disks.clone();
        thread::spawn(move || {
            let _ = handle(stream, &root, &media, &disks);
        });
    }
    Ok(())
}

fn site_root() -> Result<PathBuf, String> {
    let mut starts = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            starts.push(dir.to_path_buf());
        }
    }
    for start in starts {
        for dir in start.ancestors() {
            if dir.join("web/index.html").is_file() {
                return Ok(dir.to_path_buf());
            }
        }
    }
    Err("web/index.html not found".into())
}

fn handle(mut stream: TcpStream, root: &Path, media: &Path, disks: &[PathBuf]) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 8192 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.split("\r\n");
    let Some(request) = lines.next() else {
        return Ok(());
    };
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    if method != "GET" && method != "HEAD" {
        return write_response(&mut stream, 405, "text/plain", b"method not allowed", method == "HEAD");
    }
    let path = target.split(['?', '#']).next().unwrap_or("/");
    if path == "/cli.json" {
        let body = cli_json(disks);
        return write_response(&mut stream, 200, "application/json", body.as_bytes(), method == "HEAD");
    }
    if let Some(index) = path.strip_prefix("/cli/").and_then(|s| s.parse::<usize>().ok()) {
        let Some(file) = disks.get(index) else {
            return write_response(&mut stream, 404, "text/plain", b"not found", method == "HEAD");
        };
        let Ok(body) = fs::read(file) else {
            return write_response(&mut stream, 404, "text/plain", b"not found", method == "HEAD");
        };
        return write_response(&mut stream, 200, "application/octet-stream", &body, method == "HEAD");
    }
    let Some(file) = resolve(root, media, path) else {
        return write_response(&mut stream, 404, "text/plain", b"not found", method == "HEAD");
    };
    let Ok(body) = fs::read(&file) else {
        return write_response(&mut stream, 404, "text/plain", b"not found", method == "HEAD");
    };
    let kind = if path == "/about/LICENSE.txt" || path == "/about/NOTICE.txt" {
        "text/plain; charset=utf-8"
    } else {
        mime(&file)
    };
    write_response(&mut stream, 200, kind, &body, method == "HEAD")
}

fn cli_json(disks: &[PathBuf]) -> String {
    let mut out = String::from("{\"files\":[");
    for (i, path) in disks.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("disk");
        out.push_str("{\"name\":\"");
        for ch in name.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c if c.is_control() => {}
                c => out.push(c),
            }
        }
        out.push_str("\",\"url\":\"cli/");
        out.push_str(&i.to_string());
        out.push_str("\"}");
    }
    out.push_str("]}");
    out
}

fn resolve(root: &Path, media: &Path, url_path: &str) -> Option<PathBuf> {
    let decoded = percent_decode(url_path)?;
    let mut parts = Vec::new();
    for part in decoded.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains('\\') {
            return None;
        }
        parts.push(part);
    }
    let file = match parts.as_slice() {
        ["media", rest @ ..] => join(media.to_path_buf(), rest),
        ["about", "LICENSE.txt"] => root.join("LICENSE"),
        ["about", "NOTICE.txt"] => root.join("NOTICE.md"),
        ["about", "licenses", rest @ ..] => join(root.join("licenses"), rest),
        [] => root.join("web/index.html"),
        rest => {
            let path = join(root.join("web"), rest);
            if path.is_dir() { path.join("index.html") } else { path }
        }
    };
    let file = if file.is_dir() { file.join("index.html") } else { file };
    if !file.is_file() {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let media = media.canonicalize().unwrap_or_else(|_| media.to_path_buf());
    let file = file.canonicalize().ok()?;
    let allowed = [
        root.join("web"),
        media,
        root.join("licenses"),
        root.join("LICENSE"),
        root.join("NOTICE.md"),
    ];
    allowed.iter().any(|base| file.starts_with(base)).then_some(file)
}

fn join(base: PathBuf, parts: &[&str]) -> PathBuf {
    let mut path = base;
    for part in parts {
        path.push(part);
    }
    path
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = input.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn write_response(stream: &mut TcpStream, status: u16, mime: &str, body: &[u8], head: bool) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    if !head {
        stream.write_all(body)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listen_defaults_and_forms() {
        assert_eq!(parse_listen(None).unwrap(), ("127.0.0.1".into(), 8068));
        assert_eq!(parse_listen(Some("9000")).unwrap(), ("127.0.0.1".into(), 9000));
        assert_eq!(parse_listen(Some("0.0.0.0:8068")).unwrap(), ("0.0.0.0".into(), 8068));
        assert_eq!(parse_listen(Some("127.0.0.1")).unwrap(), ("127.0.0.1".into(), 8068));
        assert_eq!(parse_listen(Some("localhost")).unwrap(), ("localhost".into(), 8068));
        assert!(parse_listen(Some("0")).is_err());
        assert!(looks_like_listen("8068"));
        assert!(looks_like_listen("127.0.0.1"));
        assert!(looks_like_listen("127.0.0.1:8068"));
        assert!(!looks_like_listen("disk.xdf"));
        assert!(!looks_like_listen("--frames"));
    }

    #[test]
    fn rejects_parent_paths() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let media = std::env::temp_dir().join("x68k-serve-media");
        let _ = fs::remove_dir_all(&media);
        fs::create_dir_all(&media).unwrap();
        fs::write(media.join("rom.bin"), b"rom").unwrap();
        assert!(resolve(&root, &media, "/../LICENSE").is_none());
        assert!(resolve(&root, &media, "/media/%2e%2e/LICENSE").is_none());
        assert!(resolve(&root, &media, "/about/LICENSE.txt").is_some());
        assert!(resolve(&root, &media, "/media/rom.bin").is_some());
        let _ = fs::remove_dir_all(&media);
    }
}
