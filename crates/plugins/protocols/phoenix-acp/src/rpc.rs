use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{code, AcpError};

#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

impl Request {
    pub fn is_notification(&self) -> bool {
        self.id.is_none()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Response {
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ResponseError>,
}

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

#[derive(Debug, Clone, Serialize)]
pub struct Notification {
    pub method: String,
    pub params: Value,
}

impl Notification {
    pub fn new(method: impl Into<String>, params: Value) -> Self {
        Self {
            method: method.into(),
            params,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Outbound {
    Response(Response),
    Notification(Notification),
    Request {
        id: Value,
        method: String,
        params: Value,
    },
}

impl Outbound {
    pub fn ok(id: Value, result: Value) -> Self {
        Outbound::Response(Response {
            id,
            result: Some(result),
            error: None,
        })
    }

    pub fn err(id: Value, error: AcpError) -> Self {
        Outbound::Response(Response {
            id,
            result: None,
            error: Some(error.into()),
        })
    }

    pub fn notify(method: impl Into<String>, params: Value) -> Self {
        Outbound::Notification(Notification::new(method, params))
    }

    pub fn request(id: Value, method: impl Into<String>, params: Value) -> Self {
        Outbound::Request {
            id,
            method: method.into(),
            params,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Incoming {
    Request(Request),
    Response {
        id: Value,
        result: Option<Value>,
        error: Option<ResponseError>,
    },
}

pub fn parse_message(line: &str) -> Result<Incoming, Box<(Option<Value>, AcpError)>> {
    let value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(error) => {
            return Err(Box::new((
                None,
                AcpError::new(
                    code::PARSE_ERROR,
                    format!("the message is not valid JSON: {error}"),
                ),
            )))
        }
    };
    let Some(object) = value.as_object() else {
        return Err(Box::new((
            None,
            AcpError::new(code::INVALID_REQUEST, "the message is not a JSON object"),
        )));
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
        return Err(Box::new((
            object.get("id").cloned(),
            AcpError::new(code::INVALID_REQUEST, "the message has no `method`"),
        )));
    }
    let method = match object.get("method").and_then(Value::as_str) {
        Some(method) => method.to_string(),
        None => {
            return Err(Box::new((
                object.get("id").cloned(),
                AcpError::new(code::INVALID_REQUEST, "the message has no `method`"),
            )))
        }
    };
    Ok(Incoming::Request(Request {
        id: object.get("id").cloned(),
        method,
        params: object.get("params").cloned().unwrap_or(Value::Null),
    }))
}

pub fn parse_request(line: &str) -> Result<Request, Box<(Option<Value>, AcpError)>> {
    match parse_message(line)? {
        Incoming::Request(request) => Ok(request),
        Incoming::Response { id, .. } => Err(Box::new((
            Some(id),
            AcpError::new(
                code::INVALID_REQUEST,
                "the message is a response, not a request",
            ),
        ))),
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
        let (id, error) = *parse_request("{not json").expect_err("refused");
        assert!(id.is_none());
        assert_eq!(error.code, code::PARSE_ERROR);
    }

    #[test]
    fn a_message_without_a_method_is_an_invalid_request() {
        let (id, error) = *parse_request(r#"{"jsonrpc":"2.0","id":7}"#).expect_err("refused");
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
