use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug)]
pub struct Ctx {
    pub cancel: CancellationToken,
    pub span: tracing::Span,
}

impl Ctx {
    #[must_use]
    pub fn background() -> Self {
        Self {
            cancel: CancellationToken::new(),
            span: tracing::Span::none(),
        }
    }

    #[must_use]
    pub fn new() -> Self {
        Self::with_cancel(CancellationToken::new())
    }

    #[must_use]
    pub fn with_cancel(cancel: CancellationToken) -> Self {
        Self {
            cancel,
            span: tracing::Span::none(),
        }
    }

    #[must_use]
    pub fn with_span(mut self, span: tracing::Span) -> Self {
        self.span = span;
        self
    }

    #[must_use]
    pub fn child(&self) -> Self {
        Self {
            cancel: self.cancel.child_token(),
            span: self.span.clone(),
        }
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub async fn cancelled(&self) {
        self.cancel.cancelled().await;
    }
}

impl Default for Ctx {
    fn default() -> Self {
        Self::background()
    }
}
