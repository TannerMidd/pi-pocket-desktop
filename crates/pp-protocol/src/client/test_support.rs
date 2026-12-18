//! A one-request mock server for route tests: it records what the client sent and answers with fixed JSON.

use super::PocketClient;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// One request as the mock server read it.
#[derive(Debug)]
pub(crate) struct Captured {
    pub method: String,
    /// The path with its query, as sent: `/api/c/3/goal?x=1`.
    pub target: String,
    /// Header lines, lower-cased.
    pub headers: String,
    pub body: Vec<u8>,
}

impl Captured {
    pub fn body_json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|err| {
            panic!(
                "body is not JSON ({err}): {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }

    pub fn has_header(&self, line: &str) -> bool {
        self.headers.contains(&format!("{}\r\n", line.to_ascii_lowercase()))
    }

    /// Asserts the method, the path with query, the `X-Pocket: 1` header, and (for a JSON body) the body.
    pub fn assert_call(&self, method: &str, target: &str, body: Option<Value>) {
        assert_eq!(self.method, method, "method of {target}");
        assert_eq!(self.target, target, "path of the {method} call");
        if method != "GET" {
            assert!(self.has_header("x-pocket: 1"), "{method} {target} lacks X-Pocket");
        }
        assert!(
            self.has_header("authorization: bearer tok"),
            "{method} {target} lacks the token"
        );
        match body {
            Some(expected) => assert_eq!(self.body_json(), expected, "body of {method} {target}"),
            None => assert!(self.body.is_empty(), "{method} {target} sent a body"),
        }
    }
}

/// Starts a mock server that answers one request with `status` and `body`, and a client with the token `tok`.
pub(crate) async fn mock_with(
    status: &'static str,
    content_type: &'static str,
    body: Vec<u8>,
) -> (PocketClient, JoinHandle<Captured>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let header_end;
        loop {
            let n = stream.read(&mut tmp).await.unwrap();
            assert!(n > 0, "unexpected EOF before headers");
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let content_len: usize = head
            .lines()
            .find_map(|line| {
                let (k, v) = line.split_once(':')?;
                k.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while buf.len() < header_end + content_len {
            let n = stream.read(&mut tmp).await.unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let mut response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(&body);
        stream.write_all(&response).await.unwrap();
        let _ = stream.shutdown().await;

        let request_line = head.lines().next().unwrap_or_default().to_string();
        let mut parts = request_line.split(' ');
        let method = parts.next().unwrap_or_default().to_string();
        let target = parts.next().unwrap_or_default().to_string();
        let headers = head
            .split_once("\r\n")
            .map(|(_, rest)| rest.to_ascii_lowercase())
            .unwrap_or_default();
        Captured {
            method,
            target,
            headers,
            body: buf[header_end..].to_vec(),
        }
    });
    let client = PocketClient::new(format!("http://{addr}"), "tok").unwrap();
    (client, handle)
}

/// Starts a mock server that answers one request with `200 OK` and the JSON `response`.
pub(crate) async fn mock(response: &'static str) -> (PocketClient, JoinHandle<Captured>) {
    mock_with("200 OK", "application/json", response.as_bytes().to_vec()).await
}
