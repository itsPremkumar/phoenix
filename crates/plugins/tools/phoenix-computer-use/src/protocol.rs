//! The typed newline-delimited JSON protocol of the `computer-use` driver.
//!
//! Every request is one JSON object tagged with `action`; every response is
//! one JSON object with `ok` and either a payload or an `error` object.

use serde::{Deserialize, Serialize};

use crate::error::{ComputerError, ToolErrorCode};
use crate::policy::{
    ActionVerb, ComputerAction, MouseButton, ScrollDirection, Target,
};

/// One request line written to the driver's stdin.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub action: RequestAction,
}

impl Request {
    #[must_use]
    pub fn new(id: u64, action: RequestAction) -> Self {
        Self { id, action }
    }
}

/// The typed driver verbs the plugin sends.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RequestAction {
    Doctor,
    GetState {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        full: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        screenshot: bool,
    },
    Screenshot {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        base64: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        max_width: Option<u32>,
    },
    Wait {
        ms: u64,
    },
    Click {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        element: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        x: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y: Option<i32>,
        button: MouseButton,
        count: u8,
    },
    Type {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        element: Option<u64>,
        text: String,
    },
    Key {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        keys: String,
    },
    Scroll {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        element: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        dx: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        dy: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        direction: Option<ScrollDirection>,
        #[serde(skip_serializing_if = "Option::is_none")]
        amount: Option<u32>,
    },
    Drag {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        path: String,
        button: MouseButton,
    },
    SetValue {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        element: u64,
        value: String,
    },
    PerformAction {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        element: u64,
        name: String,
    },
    Focus {
        app: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        element: u64,
    },
}

impl RequestAction {
    /// A full-tree state read for one target.
    #[must_use]
    pub fn observe(target: &Target) -> Self {
        Self::GetState {
            app: target.app.clone(),
            window: target.window.clone(),
            full: true,
            screenshot: false,
        }
    }

    /// A bounded base64 screenshot request for one target.
    #[must_use]
    pub fn screenshot(target: &Target) -> Self {
        Self::Screenshot {
            app: target.app.clone(),
            window: target.window.clone(),
            base64: true,
            max_width: None,
        }
    }

    /// Translate one typed action into the driver's request shape.
    #[must_use]
    pub fn from_action(action: &ComputerAction) -> Self {
        let app = action.target.app.clone();
        let window = action.target.window.clone();
        match &action.verb {
            ActionVerb::Click {
                element,
                x,
                y,
                button,
                count,
            } => Self::Click {
                app,
                window,
                element: *element,
                x: *x,
                y: *y,
                button: *button,
                count: *count,
            },
            ActionVerb::Type { text, element } => Self::Type {
                app,
                window,
                element: *element,
                text: text.clone(),
            },
            ActionVerb::Key { keys } => Self::Key {
                app,
                window,
                keys: keys.clone(),
            },
            ActionVerb::Scroll {
                element,
                dx,
                dy,
                direction,
                amount,
            } => Self::Scroll {
                app,
                window,
                element: *element,
                dx: *dx,
                dy: *dy,
                direction: *direction,
                amount: *amount,
            },
            ActionVerb::Drag { path, button } => Self::Drag {
                app,
                window,
                path: path
                    .iter()
                    .map(|point| format!("{},{}", point.x, point.y))
                    .collect::<Vec<_>>()
                    .join(","),
                button: *button,
            },
            ActionVerb::SetValue { element, value } => Self::SetValue {
                app,
                window,
                element: *element,
                value: value.clone(),
            },
            ActionVerb::InvokeAction { element, name } => Self::PerformAction {
                app,
                window,
                element: *element,
                name: name.clone(),
            },
            ActionVerb::Focus { element } => Self::Focus {
                app,
                window,
                element: *element,
            },
        }
    }
}

/// One response line read from the driver's stdout.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Response {
    #[serde(default)]
    pub id: Option<u64>,
    pub ok: bool,
    #[serde(default)]
    pub error: Option<ErrorPayload>,
    #[serde(default)]
    pub tree: Option<String>,
    #[serde(default)]
    pub truncated: Option<bool>,
    #[serde(default)]
    pub data: Option<String>,
    #[serde(default)]
    pub content_width: Option<u32>,
    #[serde(default)]
    pub content_height: Option<u32>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub capture_source: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub frontmost_app: Option<String>,
    #[serde(default)]
    pub frontmost_window: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub window_id: Option<i64>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub displays: Option<Vec<DisplayInfo>>,
    #[serde(default)]
    pub permissions_ok: Option<bool>,
    #[serde(default)]
    pub accessibility: Option<bool>,
    #[serde(default)]
    pub missing: Option<Vec<String>>,
    #[serde(default)]
    pub fix: Option<Vec<String>>,
    #[serde(default)]
    pub fixes: Option<Vec<String>>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub identity: Option<Identity>,
    #[serde(default)]
    pub waited_ms: Option<u64>,
}

impl Response {
    /// Turn a driver failure into a typed error.
    ///
    /// # Errors
    ///
    /// Returns [`ComputerError::Tool`] carrying the driver's code, or
    /// [`ComputerError::Protocol`] when `ok` is false without an error object.
    pub fn into_result(self) -> Result<Self, ComputerError> {
        if self.ok {
            return Ok(self);
        }
        match &self.error {
            Some(error) => Err(ComputerError::Tool {
                code: ToolErrorCode::parse(&error.code),
                message: error.message.clone(),
            }),
            None => Err(ComputerError::Protocol {
                reason: "the driver reported failure without an error object".into(),
            }),
        }
    }
}

/// The driver's error object.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
}

/// One display as the driver reports it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct DisplayInfo {
    #[serde(default)]
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub scale: f64,
    #[serde(default)]
    pub is_primary: bool,
}

/// The signing identity the driver reports from `doctor`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Identity {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub bundle_id: Option<String>,
    #[serde(default)]
    pub bundled: Option<bool>,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub team_id: Option<String>,
    #[serde(default)]
    pub responsible: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::Point;
    use serde_json::json;

    #[test]
    fn a_wait_request_serializes_with_the_action_tag() {
        let request = Request::new(1, RequestAction::Wait { ms: 10 });
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({"id": 1, "action": "wait", "ms": 10})
        );
    }

    #[test]
    fn an_observation_request_asks_for_the_full_tree() {
        let request = RequestAction::observe(&Target::new("notepad.exe").with_window("0"));
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({"action": "get_state", "app": "notepad.exe", "window": "0", "full": true})
        );
    }

    #[test]
    fn a_click_action_maps_to_the_native_request() {
        let action = ComputerAction::new(
            Target::new("notepad.exe"),
            ActionVerb::Click {
                element: Some(3),
                x: None,
                y: None,
                button: MouseButton::Left,
                count: 2,
            },
        );
        let request = RequestAction::from_action(&action);
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({
                "action": "click",
                "app": "notepad.exe",
                "element": 3,
                "button": "left",
                "count": 2
            })
        );
    }

    #[test]
    fn a_drag_action_flattens_its_points() {
        let action = ComputerAction::new(
            Target::new("notepad.exe"),
            ActionVerb::Drag {
                path: vec![Point { x: 1, y: 2 }, Point { x: 3, y: 4 }],
                button: MouseButton::Left,
            },
        );
        let request = RequestAction::from_action(&action);
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["path"], "1,2,3,4");
    }

    #[test]
    fn a_tool_error_response_maps_to_the_typed_code() {
        let response: Response = serde_json::from_value(json!({
            "ok": false,
            "error": {"code": "policy_denied", "message": "app is not allowed"}
        }))
        .unwrap();
        let error = response.into_result().unwrap_err();
        assert!(matches!(
            error,
            ComputerError::Tool {
                code: ToolErrorCode::PolicyDenied,
                ..
            }
        ));
        assert_eq!(error.code(), "policy_denied");
    }

    #[test]
    fn an_unknown_tool_code_is_preserved() {
        let response: Response = serde_json::from_value(json!({
            "ok": false,
            "error": {"code": "future_code", "message": "not yet known"}
        }))
        .unwrap();
        let error = response.into_result().unwrap_err();
        assert!(matches!(
            error,
            ComputerError::Tool {
                code: ToolErrorCode::Unknown(_),
                ..
            }
        ));
        assert_eq!(error.code(), "future_code");
    }

    #[test]
    fn a_failure_without_an_error_object_is_a_protocol_error() {
        let response: Response = serde_json::from_value(json!({"ok": false})).unwrap();
        assert!(matches!(
            response.into_result(),
            Err(ComputerError::Protocol { .. })
        ));
    }

    #[test]
    fn a_doctor_response_exposes_permissions_and_identity() {
        let response: Response = serde_json::from_value(json!({
            "ok": true,
            "permissions_ok": false,
            "accessibility": true,
            "missing": ["screen_recording"],
            "fix": ["grant screen recording"],
            "fixes": ["grant screen recording"],
            "text": "permissions_ok: no",
            "identity": {"path": "C:/tools/computer-use.exe", "bundled": false},
            "portal": null,
            "session": null
        }))
        .unwrap();
        let response = response.into_result().unwrap();
        assert_eq!(response.permissions_ok, Some(false));
        assert_eq!(response.accessibility, Some(true));
        assert_eq!(response.missing, Some(vec!["screen_recording".to_owned()]));
        assert_eq!(
            response.identity.and_then(|identity| identity.path),
            Some("C:/tools/computer-use.exe".to_owned())
        );
    }

    #[test]
    fn a_screenshot_response_exposes_the_bounded_image_fields() {
        let response: Response = serde_json::from_value(json!({
            "ok": true,
            "capture_source": "xcap",
            "content_width": 64,
            "content_height": 36,
            "data": "iVBORw0KGgo=",
            "format": "png"
        }))
        .unwrap();
        assert_eq!(response.capture_source.as_deref(), Some("xcap"));
        assert_eq!(response.content_width, Some(64));
        assert_eq!(response.data.as_deref(), Some("iVBORw0KGgo="));
    }
}
