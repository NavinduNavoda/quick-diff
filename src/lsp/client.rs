//! One language server process: spawn it, frame messages to its stdin, and
//! turn its stdout into `Msg::Lsp` events. All traffic is logged at trace.

use std::path::Path;
use std::process::Stdio;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use super::transport::{Decoder, encode};
use crate::app::Msg;

/// Something that happened on a server.
#[derive(Debug)]
pub enum LspEvent {
    /// A message from the server (response, notification or request).
    Message(Value),
    /// The process exited (or its stdout closed).
    Exited,
}

/// Where an event came from: the server's index and its spawn generation
/// (so events from a previous, restarted process are ignored).
#[derive(Debug)]
pub struct Event {
    pub server: usize,
    pub generation: u64,
    pub event: LspEvent,
}

/// Spawn the server. Returns the sender for outgoing messages.
pub fn spawn(
    command: &str,
    args: &[String],
    cwd: &Path,
    server: usize,
    generation: u64,
    app: UnboundedSender<Msg>,
) -> std::io::Result<UnboundedSender<Value>> {
    let mut child = tokio::process::Command::new(command)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let mut stdout = child.stdout.take().expect("piped stdout");
    let (tx, mut rx) = unbounded_channel::<Value>();
    let name = command.to_string();
    tokio::spawn(async move {
        while let Some(v) = rx.recv().await {
            tracing::trace!(target: "quickdiff::lsp", "→ {name}: {v}");
            if stdin.write_all(&encode(&v)).await.is_err() || stdin.flush().await.is_err() {
                break;
            }
        }
    });
    let name = command.to_string();
    let app2 = app.clone();
    tokio::spawn(async move {
        let mut dec = Decoder::default();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = match stdout.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            dec.push(&buf[..n]);
            while let Some(m) = dec.next_message() {
                match m {
                    Ok(v) => {
                        tracing::trace!(target: "quickdiff::lsp", "← {name}: {v}");
                        let ev = Event {
                            server,
                            generation,
                            event: LspEvent::Message(v),
                        };
                        if app2.send(Msg::Lsp(ev)).is_err() {
                            return;
                        }
                    }
                    Err(e) => tracing::warn!("lsp {name}: {e:?}"),
                }
            }
        }
        let _ = child.wait().await;
        let _ = app2.send(Msg::Lsp(Event {
            server,
            generation,
            event: LspEvent::Exited,
        }));
    });
    let _ = app;
    Ok(tx)
}
