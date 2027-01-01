mod anthropic;
mod anthropic_callback;
mod callback;
mod github_copilot;
mod openai_codex;
mod pkce;
mod provider_http;
mod types;
mod xai;

pub use anthropic::{
    login_anthropic, refresh_anthropic_token, AnthropicCredentials,
    LOGIN_CANCELLED as ANTHROPIC_LOGIN_CANCELLED,
};
pub use callback::CodexCallbackServer;
pub use github_copilot::{
    get_github_copilot_base_url, login_github_copilot, refresh_github_copilot_token,
    CopilotCredentials, LOGIN_CANCELLED as COPILOT_LOGIN_CANCELLED,
};
pub use openai_codex::{
    login_openai_codex, refresh_openai_codex_token, CodexLoginUi, OAuthCredentials,
    DEFAULT_ORIGINATOR, LOGIN_CANCELLED,
};
pub use provider_http::{
    ProviderHttp, ProviderHttpMethod, ProviderHttpRequest, ProviderHttpResponse,
    ReqwestProviderHttp,
};
pub use types::{OAuthLoginUi, OAuthPrompt};
pub use xai::{
    login_xai, refresh_xai_token, XaiCredentials, LOGIN_CANCELLED as XAI_LOGIN_CANCELLED,
};

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

pub(crate) type ManualOAuthCodeFuture<'a> =
    Pin<Box<dyn Future<Output = Option<String>> + Send + 'a>>;

pub(crate) enum OAuthCodeInputRace<T> {
    Cancelled,
    Callback(Option<T>),
    Manual(Option<String>),
}

pub(crate) fn manual_oauth_code_answer<'a>(
    manual: Option<ManualOAuthCodeFuture<'a>>,
) -> (bool, ManualOAuthCodeFuture<'a>) {
    let available = manual.is_some();
    let answer = Box::pin(async move {
        match manual {
            Some(future) => future.await,
            None => std::future::pending::<Option<String>>().await,
        }
    });
    (available, answer)
}

pub(crate) async fn race_oauth_code_inputs<T, CallbackFuture>(
    callback: CallbackFuture,
    manual: &mut ManualOAuthCodeFuture<'_>,
    mut is_cancelled: impl FnMut() -> bool,
) -> OAuthCodeInputRace<T>
where
    CallbackFuture: Future<Output = Option<T>>,
{
    tokio::pin!(callback);
    let mut tick = tokio::time::interval(http_util::CANCEL_POLL_INTERVAL);
    loop {
        if is_cancelled() {
            return OAuthCodeInputRace::Cancelled;
        }
        tokio::select! {
            _ = tick.tick() => {}
            code = &mut callback => return OAuthCodeInputRace::Callback(code),
            answer = manual.as_mut() => return OAuthCodeInputRace::Manual(answer),
        }
    }
}

#[cfg(test)]
mod code_input_race_tests {
    use super::*;

    #[tokio::test]
    async fn callback_result_wins_when_manual_input_is_pending() {
        let (_, mut manual) = manual_oauth_code_answer(None);
        let result =
            race_oauth_code_inputs(std::future::ready(Some("code")), &mut manual, || false).await;

        assert!(matches!(result, OAuthCodeInputRace::Callback(Some("code"))));
    }

    #[tokio::test]
    async fn manual_input_wins_when_callback_is_pending() {
        let (_, mut manual) =
            manual_oauth_code_answer(Some(Box::pin(async { Some("pasted".to_string()) })));
        let result =
            race_oauth_code_inputs(std::future::pending::<Option<()>>(), &mut manual, || false)
                .await;

        assert!(matches!(
            result,
            OAuthCodeInputRace::Manual(Some(code)) if code == "pasted"
        ));
    }

    #[tokio::test]
    async fn cancellation_stops_the_code_input_race() {
        let (_, mut manual) = manual_oauth_code_answer(None);
        let result =
            race_oauth_code_inputs(std::future::pending::<Option<()>>(), &mut manual, || true)
                .await;

        assert!(matches!(result, OAuthCodeInputRace::Cancelled));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexHttpResponse {
    pub status: u16,
    pub body: String,
}

impl CodexHttpResponse {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

pub trait CodexHttp: Send + Sync {
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        body: &'a str,
        timeout_ms: u64,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<CodexHttpResponse, String>> + Send + 'a>>;
}

pub struct ReqwestCodexHttp;

impl Default for ReqwestCodexHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl ReqwestCodexHttp {
    #[must_use]
    pub fn new() -> Self {
        ReqwestCodexHttp
    }
}

impl CodexHttp for ReqwestCodexHttp {
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        body: &'a str,
        timeout_ms: u64,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<CodexHttpResponse, String>> + Send + 'a>>
    {
        Box::pin(async move {
            let client = crate::utils_inner::tls::http_client_builder()?
                .timeout(Duration::from_millis(timeout_ms))
                .build()
                .map_err(|error| error.to_string())?;
            let response = client
                .post(url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(body.to_string())
                .send()
                .await
                .map_err(|error| {
                    if error.is_timeout() {
                        "the token request timed out".to_string()
                    } else {
                        error.to_string()
                    }
                })?;
            let status = response.status().as_u16();
            let body = response.text().await.map_err(|error| error.to_string())?;
            Ok(CodexHttpResponse { status, body })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ScriptedHttp(std::collections::HashMap<String, CodexHttpResponse>);

    impl ScriptedHttp {
        fn entry(url: &str, status: u16, body: &str) -> (String, CodexHttpResponse) {
            (
                url.to_string(),
                CodexHttpResponse {
                    status,
                    body: body.to_string(),
                },
            )
        }
    }

    impl CodexHttp for ScriptedHttp {
        fn post_form<'a>(
            &'a self,
            url: &'a str,
            _body: &'a str,
            _timeout_ms: u64,
        ) -> std::pin::Pin<Box<dyn Future<Output = Result<CodexHttpResponse, String>> + Send + 'a>>
        {
            let result = self.0.get(url).cloned();
            Box::pin(async move { result.ok_or_else(|| format!("{url} was not scripted")) })
        }
    }

    #[tokio::test]
    async fn the_seam_serves_scripted_responses() {
        let http = ScriptedHttp(
            [ScriptedHttp::entry(
                "https://fixture.example/token",
                200,
                r#"{"ok":true}"#,
            )]
            .into_iter()
            .collect(),
        );
        let response = http
            .post_form("https://fixture.example/token", "", 1)
            .await
            .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.body, r#"{"ok":true}"#);
        assert!(response.ok());
        assert!(http
            .post_form("https://other.example/token", "", 1)
            .await
            .is_err());
    }
}

pub mod http_util;
