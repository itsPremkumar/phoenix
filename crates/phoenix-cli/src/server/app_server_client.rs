//! The app-server protocol types and a small client.
//!
//! The protocol is newline-delimited JSON-RPC 2.0 over stdio. This module holds the
//! request/response shapes and a client that speaks them, so an editor integration can
//! drive Phoenix without hand-rolling the transport.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A request the client sends to the app server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub jsonrpc: String,
    pub id: Value,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl Request {
    pub fn new(id: u64, method: &str, params: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id: Value::Number(id.into()),
            method: method.into(),
            params: Some(params),
        }
    }
}

/// A response the app server sends to the client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

/// The error body of a JSON-RPC response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: i32,
    pub message: String,
}

/// A notification the app server sends without being asked.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notification {
    pub jsonrpc: String,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

/// A client for the app-server protocol.
pub struct AppServerClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl AppServerClient {
    /// Start `phoenix app-server` and connect to it.
    pub fn start() -> Result<Self> {
        Self::start_with("phoenix", &["app-server".to_string()])
    }

    /// Start the app server with an explicit command.
    pub fn start_with(command: &str, args: &[String]) -> Result<Self> {
        let mut child = Command::new(command)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("cannot start `{command}`"))?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 0,
        })
    }

    /// Send a request and wait for its response.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let request = Request::new(self.next_id, method, params);
        let payload = serde_json::to_string(&request)?;
        self.stdin.write_all(payload.as_bytes())?;
        self.stdin.write_all(b"\n")?;
        self.stdin.flush()?;
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line)?;
            if read == 0 {
                bail!("the app server closed the connection");
            }
            let value: Value = serde_json::from_str(line.trim())?;
            // A notification has no id; keep reading until the response arrives.
            if value.get("id").is_none() {
                continue;
            }
            let response: Response = serde_json::from_value(value)?;
            if let Some(error) = response.error {
                bail!("the app server answered with an error: {}", error.message);
            }
            return Ok(response.result.unwrap_or(Value::Null));
        }
    }

    /// Read the next notification, if the server sent one.
    pub fn next_notification(&mut self) -> Result<Option<Notification>> {
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let value: Value = serde_json::from_str(line.trim())?;
        if value.get("id").is_some() {
            return Ok(None);
        }
        Ok(serde_json::from_value(value).ok())
    }

    /// Create a conversation and return its thread id.
    pub fn new_conversation(&mut self, title: &str) -> Result<String> {
        let result = self.call("newConversation", json!({ "title": title }))?;
        result["threadId"]
            .as_str()
            .map(|value| value.to_string())
            .context("the app server did not return a thread id")
    }

    /// Send a user turn and return the server's answer.
    pub fn send_user_turn(&mut self, thread_id: &str, text: &str) -> Result<Value> {
        self.call(
            "sendUserTurn",
            json!({ "threadId": thread_id, "text": text }),
        )
    }

    /// Ask the server to interrupt the active turn.
    pub fn interrupt(&mut self, thread_id: &str) -> Result<Value> {
        self.call("interrupt", json!({ "threadId": thread_id }))
    }
}

impl Drop for AppServerClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_written_as_one_json_line() {
        let request = Request::new(1, "initialize", json!({}));
        let line = serde_json::to_string(&request).unwrap();
        assert!(!line.contains('\n'));
        let parsed: Request = serde_json::from_str(&line).unwrap();
        assert_eq!(parsed.method, "initialize");
        assert_eq!(parsed.jsonrpc, "2.0");
    }
}
