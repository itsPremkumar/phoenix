//! The JSON-RPC 2.0 envelope and the newline-delimited framing.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{code, AcpError};

/// A JSON-RPC 2.0 request from a client.
#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    /// The request id. A notification has none.
    #[serde(default)]
    pub id: Option<Value>,
    /// The method name.
    pub method: String,
    /// The parameters.
    #[serde(default)]
    pub params: Value,
}

impl Request {
    /// Whether the request is a notification (no id, no response expected).
    pub fn is_notification(&self) -> bool {
        self.id.is_none()
    }
}

/// A JSON-RPC 2.0 response.
#[derive(Debug, Clone, Serialize)]
pub struct Response {
    /// The id of the request this answers.
    pub id: Value,
    /// The result, when the call succeeded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// The error, when the call failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ResponseError>,
}

/// A JSON-RPC 2.0 error object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResponseError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl From<AcpError> for ResponseError {
    fn from(error: AcpError) -> Self {
        Self {
            code: error.code,
            message: error.message,
            data: error.data,
        }
    }
}

/// A JSON-RPC 2.0 notification.
#[derive(Debug, Clone, Serialize)]
pub struct Notification {
    pub method: String,
    pub params: Value,
}

impl Notification {
    /// Build a notification.
    pub fn new(method: impl Into<String>, params: Value) -> Self {
        Self {
            method: method.into(),
            params,
        }
    }
}

/// A message the server writes to the client.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Outbound {
    /// A response to a client request.
    Response(Response),
    /// A notification.
    Notification(Notification),
    /// A request to the client.
    Request {
        id: Value,
        method: String,
        params: Value,
    },
}

impl Outbound {
    /// A successful response.
    pub fn ok(id: Value, result: Value) -> Self {
        Outbound::Response(Response {
            id,
            result: Some(result),
            error: None,
        })
    }

    /// A failed response.
    pub fn err(id: Value, error: AcpError) -> Self {
        Outbound::Response(Response {
            id,
            result: None,
            error: Some(error.into()),
        })
    }

    /// A notification.
    pub fn notify(method: impl Into<String>, params: Value) -> Self {
        Outbound::Notification(Notification::new(method, params))
    }

    /// A request to the client.
    pub fn request(id: Value, method: impl Into<String>, params: Value) -> Self {
        Outbound::Request {
            id,
            method: method.into(),
            params,
        }
    }
}

/// A message the client sends.
#[derive(Debug, Clone)]
pub enum Incoming {
    /// A request or a notification.
    Request(Request),
    /// The client's answer to a server-initiated request.
    Response {
        id: Value,
        result: Option<Value>,
        error: Option<ResponseError>,
    },
}

/// Parse one line into a message.
///
/// A line that is not a JSON object is a parse error; a line that is an object without a
/// `method` is an invalid request — unless it carries a `result` or an `error`, in which
/// case it is the client's answer to a request Phoenix sent.
pub fn parse_message(line: &str) -> Result<Incoming, (Option<Value>, AcpError)> {
    let value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(error) => {
            return Err((
                None,
                AcpError::new(
                    code::PARSE_ERROR,
                    format!("the message is not valid JSON: {error}"),
                ),
            ))
        }
    };
    let Some(object) = value.as_object() else {
        return Err((
            None,
            AcpError::new(code::INVALID_REQUEST, "the message is not a JSON object"),
        ));
    };
    if !object.contains_key("method") {
        if object.contains_key("result") || object.contains_key("error") {
            let id = object.get("id").cloned().unwrap_or(Value::Null);
            let result = object.get("result").cloned();
            let error = object
                .get("error")
                .and_then(|error| serde_json::from_value::<ResponseError>(error.clone()).ok());
            return Ok(Incoming::Response { id, result, error });
        }
        return Err((
            object.get("id").cloned(),
            AcpError::new(code::INVALID_REQUEST, "the message has no `method`"),
        ));
    }
    let method = match object.get("method").and_then(Value::as_str) {
        Some(method) => method.to_string(),
        None => {
            return Err((
                object.get("id").cloned(),
                AcpError::new(code::INVALID_REQUEST, "the message has no `method`"),
            ))
        }
    };
    Ok(Incoming::Request(Request {
        id: object.get("id").cloned(),
        method,
        params: object.get("params").cloned().unwrap_or(Value::Null),
    }))
}

/// Parse one line into a request.
///
/// A line that is not a JSON object is a parse error; a line that is an object without a
/// `method` is an invalid request.
pub fn parse_request(line: &str) -> Result<Request, (Option<Value>, AcpError)> {
    match parse_message(line)? {
        Incoming::Request(request) => Ok(request),
        Incoming::Response { id, .. } => Err((
            Some(id),
            AcpError::new(
                code::INVALID_REQUEST,
                "the message is a response, not a request",
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_request_parses() {
        let request =
            parse_request(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
                .expect("parses");
        assert_eq!(request.method, "initialize");
        assert_eq!(request.id, Some(json!(1)));
        assert!(!request.is_notification());
    }

    #[test]
    fn a_notification_has_no_id() {
        let request =
            parse_request(r#"{"jsonrpc":"2.0","method":"session/cancel"}"#).expect("parses");
        assert!(request.is_notification());
    }

    #[test]
    fn invalid_json_is_a_parse_error() {
        let (id, error) = parse_request("{not json").expect_err("refused");
        assert!(id.is_none());
        assert_eq!(error.code, code::PARSE_ERROR);
    }

    #[test]
    fn a_message_without_a_method_is_an_invalid_request() {
        let (id, error) = parse_request(r#"{"jsonrpc":"2.0","id":7}"#).expect_err("refused");
        assert_eq!(id, Some(json!(7)));
        assert_eq!(error.code, code::INVALID_REQUEST);
    }

    #[test]
    fn an_outbound_response_is_tagged() {
        let json =
            serde_json::to_value(Outbound::ok(json!(1), json!({"ok": true}))).expect("serializes");
        assert_eq!(json["id"], 1);
        assert_eq!(json["result"]["ok"], true);
        assert!(json.get("error").is_none());
    }

    #[test]
    fn an_outbound_error_carries_the_code() {
        let json = serde_json::to_value(Outbound::err(json!(1), AcpError::internal("boom")))
            .expect("serializes");
        assert_eq!(json["error"]["code"], code::INTERNAL_ERROR);
        assert_eq!(json["error"]["message"], "boom");
    }
}
