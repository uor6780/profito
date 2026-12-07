//! `profito pair` and `profito healthcheck`: tiny clients of the running daemon's loopback API (no HTTP library needed).
use crate::Args;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// One HTTP/1.1 request to the daemon on 127.0.0.1. Returns `(status, body)`.
async fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String)> {
    let mut s = tokio::time::timeout(std::time::Duration::from_secs(5), tokio::net::TcpStream::connect(("127.0.0.1", port)))
        .await
        .context("timed out")?
        .with_context(|| format!("no Profito is answering on 127.0.0.1:{port} (is it running? use --port)"))?;
    let body = body.unwrap_or("");
    let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Profito: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).await?;
    let mut buf = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(10), s.read_to_end(&mut buf)).await.context("timed out")??;
    let text = String::from_utf8_lossy(&buf).to_string();
    let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).context("not an HTTP answer")?;
    let rest = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") { dechunk(rest) } else { rest.to_string() };
    Ok((status, rest))
}

fn dechunk(mut s: &str) -> String {
    let mut out = String::new();
    while let Some((len, rest)) = s.split_once("\r\n") {
        let n = usize::from_str_radix(len.trim(), 16).unwrap_or(0);
        if n == 0 || rest.len() < n {
            break;
        }
        out.push_str(&rest[..n]);
        s = rest[n..].trim_start_matches("\r\n");
    }
    out
}

fn port_of(args: &Args) -> u16 {
    args.port.unwrap_or(8787)
}

pub async fn healthcheck(args: &Args) -> Result<()> {
    let (status, _) = http(port_of(args), "GET", "/api/health", None).await?;
    if status == 200 {
        Ok(())
    } else {
        bail!("health check answered {status}")
    }
}

/// Switches the phone listener on, asks for a one-time pairing link and prints it as text and as a QR for the terminal.
pub async fn pair(args: &Args) -> Result<()> {
    let port = port_of(args);
    let (s, b) = http(port, "POST", "/api/remote/enable", Some(r#"{"enabled":true}"#)).await?;
    let v: Value = serde_json::from_str(&b).unwrap_or(Value::Null);
    if s != 200 {
        bail!("could not switch on the phone remote: {}", v["error"].as_str().unwrap_or(&b));
    }
    if let Some(e) = v["error"].as_str() {
        bail!("{e}");
    }
    let (s, b) = http(port, "POST", "/api/remote/pair", Some("{}")).await?;
    let v: Value = serde_json::from_str(&b).unwrap_or(Value::Null);
    if s != 200 {
        bail!("{}", v["error"].as_str().unwrap_or("could not create a pairing code"));
    }
    let url = v["url"].as_str().context("no link in the answer")?;
    println!("\nScan this with the phone's camera (it works for {} seconds, once):\n", v["expiresInSecs"].as_u64().unwrap_or(120));
    println!("{}", profito_api::qr_text(url));
    println!("{url}\n");
    println!("Anyone who gets this link in the next minutes can pair their phone: do not paste it anywhere else.");
    Ok(())
}
