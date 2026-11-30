//! JSON-RPC framing over stdio (`Content-Length` headers), written by hand.

use serde_json::{Value, json};

/// Frame a message.
pub fn encode(v: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(v).expect("json");
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(&body);
    out
}

/// Incremental decoder: push bytes as they arrive, pop whole messages.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum DecodeError {
    BadHeader(String),
    BadJson(String),
}

impl Decoder {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next complete message, if one is buffered.
    pub fn next_message(&mut self) -> Option<Result<Value, DecodeError>> {
        let end = self.buf.windows(4).position(|w| w == b"\r\n\r\n")?;
        let header = String::from_utf8_lossy(&self.buf[..end]).into_owned();
        let mut len: Option<usize> = None;
        for line in header.split("\r\n") {
            if let Some((k, v)) = line.split_once(':')
                && k.trim().eq_ignore_ascii_case("content-length")
            {
                len = v.trim().parse().ok();
            }
        }
        let Some(len) = len else {
            self.buf.drain(..end + 4);
            return Some(Err(DecodeError::BadHeader(header)));
        };
        let start = end + 4;
        if self.buf.len() < start + len {
            return None;
        }
        let body: Vec<u8> = self.buf[start..start + len].to_vec();
        self.buf.drain(..start + len);
        Some(serde_json::from_slice(&body).map_err(|e| DecodeError::BadJson(e.to_string())))
    }
}

pub fn request(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

pub fn response(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// `$/cancelRequest` for an in-flight request.
pub fn cancel(id: i64) -> Value {
    notification("$/cancelRequest", json!({"id": id}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_in_pieces() {
        let a = request(1, "initialize", json!({"x": "é"}));
        let b = notification("initialized", json!({}));
        let mut bytes = encode(&a);
        bytes.extend(encode(&b));
        let mut d = Decoder::default();
        // feed one byte at a time
        let mut got = Vec::new();
        for byte in bytes {
            d.push(&[byte]);
            while let Some(m) = d.next_message() {
                got.push(m.unwrap());
            }
        }
        assert_eq!(got, vec![a, b]);
    }

    #[test]
    fn content_length_counts_bytes() {
        let v = json!({"s": "😀"});
        let e = encode(&v);
        let s = String::from_utf8(e).unwrap();
        let body = serde_json::to_string(&v).unwrap();
        assert!(s.starts_with(&format!("Content-Length: {}\r\n\r\n", body.len())));
    }

    #[test]
    fn extra_headers_and_bad_input() {
        let mut d = Decoder::default();
        d.push(b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\nContent-Length: 2\r\n\r\n{}");
        assert_eq!(d.next_message(), Some(Ok(json!({}))));
        d.push(b"X: y\r\n\r\n");
        assert!(matches!(
            d.next_message(),
            Some(Err(DecodeError::BadHeader(_)))
        ));
        d.push(b"Content-Length: 3\r\n\r\n{x}");
        assert!(matches!(
            d.next_message(),
            Some(Err(DecodeError::BadJson(_)))
        ));
        assert_eq!(d.next_message(), None);
    }

    #[test]
    fn cancel_message() {
        assert_eq!(cancel(7)["params"]["id"], 7);
        assert_eq!(cancel(7)["method"], "$/cancelRequest");
    }
}
