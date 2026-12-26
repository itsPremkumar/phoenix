use super::*;
use phoenix_core::{BudgetTracker, CostReservation, ModelDescriptor};

#[derive(Clone)]
pub(super) struct ScopedModelBudget {
    budgets: Vec<Arc<BudgetTracker>>,
    pub(super) run_id: String,
}

impl ModelRouter {
    pub fn with_scoped_budget(mut self, budget: Arc<BudgetTracker>, run_id: String) -> Self {
        match &mut self.scoped_budget {
            Some(scope) => {
                if !scope.budgets.iter().any(|old| Arc::ptr_eq(old, &budget)) {
                    scope.budgets.push(budget);
                }
                scope.run_id = run_id;
            }
            None => {
                self.scoped_budget = Some(ScopedModelBudget {
                    budgets: vec![budget],
                    run_id,
                })
            }
        }
        self
    }

    pub fn accounts_usage_for(&self, budget: &Arc<BudgetTracker>) -> bool {
        self.scoped_budget
            .as_ref()
            .is_some_and(|scope| scope.budgets.iter().any(|old| Arc::ptr_eq(old, budget)))
    }

    pub(super) fn reserve_scoped_request(
        &self,
        descriptor: &ModelDescriptor,
        request: &ChatRequest,
    ) -> PResult<(ChatRequest, Vec<CostReservation>)> {
        let Some(scope) = &self.scoped_budget else {
            return Ok((request.clone(), Vec::new()));
        };
        for budget in &scope.budgets {
            budget.check()?;
        }
        let mut bounded = request.clone();
        bounded.max_tokens = Some(
            request
                .max_tokens
                .or(descriptor.max_output_tokens)
                .unwrap_or(8192)
                .min(descriptor.max_output_tokens.unwrap_or(u32::MAX)),
        );
        let free = descriptor.tags.iter().any(|tag| tag == "cost:free");
        let upper = if scope
            .budgets
            .iter()
            .any(|budget| budget.budget().max_cost_micros.is_some())
            && !free
        {
            let pricing = descriptor.pricing;
            if pricing.is_zero()
                || !pricing.input_per_million.is_finite()
                || pricing.input_per_million < 0.0
                || !pricing.output_per_million.is_finite()
                || pricing.output_per_million < 0.0
                || pricing
                    .cached_input_per_million
                    .is_some_and(|price| !price.is_finite() || price < 0.0)
            {
                return Err(PhoenixError::BudgetExhausted("capped execution requires configured/verified pricing or an explicit cost:free declaration".into()));
            }
            let context_window = descriptor
                .context_window
                .filter(|window| *window > 0)
                .ok_or_else(|| {
                    PhoenixError::BudgetExhausted(
                        "a priced capped model requires a verified maximum context window".into(),
                    )
                })?;
            let input_rate = pricing
                .input_per_million
                .max(pricing.cached_input_per_million.unwrap_or(0.0));
            let cost = input_rate * f64::from(context_window)
                + pricing.output_per_million * f64::from(bounded.max_tokens.unwrap_or(0));
            if !cost.is_finite() || cost > u64::MAX as f64 {
                return Err(PhoenixError::BudgetExhausted(
                    "model cost bound is invalid".into(),
                ));
            }
            cost.ceil() as u64
        } else {
            0
        };
        if request
            .extra
            .get("n")
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|count| count > 1)
            || request
                .extra
                .get("best_of")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|count| count > 1)
            || request
                .extra
                .get("extra_body")
                .and_then(serde_json::Value::as_object)
                .is_some_and(|body| {
                    [
                        "max_tokens",
                        "max_completion_tokens",
                        "max_output_tokens",
                        "n",
                        "best_of",
                    ]
                    .iter()
                    .any(|key| body.contains_key(*key))
                })
        {
            return Err(PhoenixError::PermissionDenied(
                "provider extras may not replace scoped generation/cost bounds".into(),
            ));
        }
        let mut reservations = Vec::new();
        for budget in &scope.budgets {
            match budget.reserve_cost(upper) {
                Ok(reservation) => reservations.push(reservation),
                Err(error) => {
                    for reservation in reservations {
                        reservation.release_unspent();
                    }
                    return Err(error);
                }
            }
        }
        Ok((bounded, reservations))
    }
}

pub(super) fn cost_is_free(descriptor: &phoenix_core::ModelDescriptor) -> bool {
    descriptor.tags.iter().any(|tag| tag == "cost:free")
}

pub(super) fn release_failed_attempt(
    reservations: Vec<phoenix_core::CostReservation>,
    error: &PhoenixError,
) {
    if matches!(error, PhoenixError::RateLimited { .. } | PhoenixError::Provider { status: Some(400..=407 | 409..=499), .. })
        || error.is_client_error()
    {
        for reservation in reservations {
            reservation.release_unspent();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(pricing: phoenix_core::Pricing, free: bool) -> ModelDescriptor {
        let model = phoenix_config::ModelConfig {
            id: "priced".into(),
            provider: "provider".into(),
            model: "test".into(),
            pricing,
            context_window: Some(100),
            max_output_tokens: Some(10),
            tags: if free {
                vec!["cost:free".into()]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        crate::ModelRegistry::build(&[model], &[])
            .get("priced")
            .unwrap()
            .clone()
    }

    #[test]
    fn first_call_unknown_prices_and_extra_generation_are_refused() {
        let budget = Arc::new(BudgetTracker::new(phoenix_core::Budget::interactive()));
        let router = ModelRouter::new(
            Vec::new(),
            crate::ModelRegistry::build(&[], &[]),
            None,
            None,
        )
        .with_scoped_budget(budget, "run-one".into());
        let request = ChatRequest::new("priced", Vec::new());
        assert!(router
            .reserve_scoped_request(&descriptor(Default::default(), false), &request)
            .is_err());
        let mut extra = request.clone();
        extra.extra.insert("n".into(), serde_json::json!(2));
        assert!(router
            .reserve_scoped_request(&descriptor(Default::default(), true), &extra)
            .is_err());
    }

    #[test]
    fn the_declared_context_and_output_bound_are_reserved_and_tightened() {
        let budget = Arc::new(BudgetTracker::new(phoenix_core::Budget {
            max_cost_micros: Some(120),
            ..Default::default()
        }));
        let router = ModelRouter::new(
            Vec::new(),
            crate::ModelRegistry::build(&[], &[]),
            None,
            None,
        )
        .with_scoped_budget(budget.clone(), "run-one".into());
        let model = descriptor(
            phoenix_core::Pricing {
                input_per_million: 1.0,
                output_per_million: 2.0,
                ..Default::default()
            },
            false,
        );
        let (request, reservations) = router
            .reserve_scoped_request(
                &model,
                &ChatRequest::new("priced", Vec::new()).with_max_tokens(500),
            )
            .unwrap();
        assert_eq!(request.max_tokens, Some(10));
        assert!(budget.reserve_cost(1).is_err());
        for reservation in reservations {
            reservation.release_unspent();
        }
        assert!(budget.reserve_cost(1).is_ok());
    }

    struct Provider(std::sync::atomic::AtomicUsize);

    #[async_trait::async_trait]
    impl crate::ChatProvider for Provider {
        fn id(&self) -> &str {
            "provider"
        }
        fn kind(&self) -> phoenix_core::ProviderKind {
            phoenix_core::ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, request: &ChatRequest) -> PResult<ChatResponse> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(ChatResponse {
                content: "measured response".into(),
                tool_calls: Vec::new(),
                reasoning_content: None,
                finish_reason: phoenix_core::FinishReason::Stop,
                usage: Some(Usage {
                    input_tokens: 1,
                    output_tokens: 2,
                    ..Default::default()
                }),
                model: request.model.clone(),
                latency_ms: 0,
                raw_finish: None,
            })
        }
        async fn stream(&self, _request: ChatRequest) -> PResult<ChatStream> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Box::pin(futures_util::stream::iter([Ok(
                crate::ChatChunk {
                    delta_text: "response".into(),
                    usage: Some(Usage {
                        input_tokens: 1,
                        output_tokens: 2,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )])))
        }
        async fn list_models(&self) -> PResult<Vec<crate::UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(&self, _model: &str, _texts: &[String]) -> PResult<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    fn fixture(
        pricing: phoenix_core::Pricing,
        fallbacks: Vec<String>,
    ) -> (ModelRouter, Arc<Provider>, Arc<BudgetTracker>) {
        let models = [
            phoenix_config::ModelConfig {
                id: "priced".into(),
                provider: "provider".into(),
                model: "test".into(),
                pricing,
                context_window: Some(100),
                max_output_tokens: Some(10),
                fallbacks,
                ..Default::default()
            },
            phoenix_config::ModelConfig {
                id: "free".into(),
                provider: "provider".into(),
                model: "other".into(),
                tags: vec!["cost:free".into()],
                ..Default::default()
            },
        ];
        let provider = Arc::new(Provider(std::sync::atomic::AtomicUsize::new(0)));
        let budget = Arc::new(BudgetTracker::new(phoenix_core::Budget::interactive()));
        let router = ModelRouter::new(
            vec![provider.clone()],
            crate::ModelRegistry::build(&models, &[]),
            None,
            None,
        )
        .with_scoped_budget(budget.clone(), "bound-run".into());
        (router, provider, budget)
    }

    #[tokio::test]
    async fn unknown_primary_pricing_cannot_escape_to_a_free_fallback_or_auxiliary_route() {
        let (router, provider, _) = fixture(Default::default(), vec!["free".into()]);
        let request = ChatRequest::new("priced", Vec::new());
        assert!(matches!(
            router.complete(&request).await,
            Err(PhoenixError::BudgetExhausted(_))
        ));
        assert!(matches!(
            router.complete_auxiliary(&request, Some("priced")).await,
            Err(PhoenixError::BudgetExhausted(_))
        ));
        assert!(matches!(
            router.stream(request).await,
            Err(PhoenixError::BudgetExhausted(_))
        ));
        assert_eq!(provider.0.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn buffered_and_streamed_costs_are_visible_and_accounted_once() {
        let (router, provider, budget) = fixture(
            phoenix_core::Pricing {
                input_per_million: 1.0,
                output_per_million: 2.0,
                ..Default::default()
            },
            Vec::new(),
        );
        let request = ChatRequest::new("priced", Vec::new());
        let response = router.complete(&request).await.unwrap();
        assert_eq!(
            response
                .usage
                .expect("the priced provider reported usage")
                .cost_usd(),
            Some(0.000005)
        );
        let mut stream = router.stream(request).await.unwrap();
        let first = stream.next().await.unwrap().unwrap();
        assert_eq!(first.usage.unwrap().cost_usd(), Some(0.000005));
        assert!(stream.next().await.is_none());
        assert_eq!(budget.snapshot().cost_micros, 10);
        assert_eq!(budget.snapshot().input_tokens, 2);
        assert_eq!(provider.0.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn dropping_a_priced_stream_preserves_an_indeterminate_reservation() {
        let (router, _, budget) = fixture(
            phoenix_core::Pricing {
                input_per_million: 1.0,
                output_per_million: 2.0,
                ..Default::default()
            },
            Vec::new(),
        );
        let stream = router
            .stream(ChatRequest::new("priced", Vec::new()))
            .await
            .unwrap();
        drop(stream);
        assert!(budget.cost_is_indeterminate());
        assert_eq!(budget.snapshot().cost_micros, 120);
    }

    #[derive(Default)]
    struct AccountingSink(std::sync::Mutex<Vec<crate::UsageRecord>>);

    #[async_trait::async_trait]
    impl crate::UsageSink for AccountingSink {
        async fn record(&self, record: crate::UsageRecord) -> phoenix_core::Result<()> {
            self.0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(record);
            Ok(())
        }
    }

    fn priced_stream_router(
        provider: Arc<dyn crate::ChatProvider>,
        sink: Arc<AccountingSink>,
        budget: Arc<BudgetTracker>,
    ) -> ModelRouter {
        let models = [phoenix_config::ModelConfig {
            id: "priced".into(),
            provider: "provider".into(),
            model: "test".into(),
            pricing: phoenix_core::Pricing {
                input_per_million: 1.0,
                output_per_million: 2.0,
                ..Default::default()
            },
            context_window: Some(100),
            max_output_tokens: Some(10),
            ..Default::default()
        }];
        ModelRouter::new(
            vec![provider],
            crate::ModelRegistry::build(&models, &[]),
            Some(sink),
            None,
        )
        .with_scoped_budget(budget, "accounting-run".into())
    }

    /// Yields one usage-bearing chunk and then fails.
    struct FailingAfterUsageProvider;

    #[async_trait::async_trait]
    impl crate::ChatProvider for FailingAfterUsageProvider {
        fn id(&self) -> &str {
            "provider"
        }
        fn kind(&self) -> phoenix_core::ProviderKind {
            phoenix_core::ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, _request: &ChatRequest) -> PResult<ChatResponse> {
            Err(PhoenixError::Internal(
                "the stream path must be used".into(),
            ))
        }
        async fn stream(&self, _request: ChatRequest) -> PResult<ChatStream> {
            Ok(Box::pin(futures_util::stream::iter([
                Ok(crate::ChatChunk {
                    delta_text: "partial".into(),
                    usage: Some(Usage {
                        input_tokens: 1,
                        output_tokens: 2,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                Err(PhoenixError::provider("provider", "the stream broke")),
            ])))
        }
        async fn list_models(&self) -> PResult<Vec<crate::UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(&self, _model: &str, _texts: &[String]) -> PResult<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    /// Yields one usage-bearing chunk and then stays pending forever.
    struct DroppableAfterUsageProvider;

    #[async_trait::async_trait]
    impl crate::ChatProvider for DroppableAfterUsageProvider {
        fn id(&self) -> &str {
            "provider"
        }
        fn kind(&self) -> phoenix_core::ProviderKind {
            phoenix_core::ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, _request: &ChatRequest) -> PResult<ChatResponse> {
            Err(PhoenixError::Internal(
                "the stream path must be used".into(),
            ))
        }
        async fn stream(&self, _request: ChatRequest) -> PResult<ChatStream> {
            Ok(Box::pin(async_stream::stream! {
                yield Ok(crate::ChatChunk {
                    usage: Some(Usage {
                        input_tokens: 1,
                        output_tokens: 2,
                        ..Default::default()
                    }),
                    ..Default::default()
                });
                std::future::pending::<()>().await;
            }))
        }
        async fn list_models(&self) -> PResult<Vec<crate::UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(&self, _model: &str, _texts: &[String]) -> PResult<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn a_failed_stream_settles_its_reservation_from_the_last_usage() {
        let sink = Arc::new(AccountingSink::default());
        let budget = Arc::new(BudgetTracker::new(phoenix_core::Budget::interactive()));
        let router = priced_stream_router(
            Arc::new(FailingAfterUsageProvider),
            sink.clone(),
            budget.clone(),
        );
        let mut stream = router
            .stream(ChatRequest::new("priced", Vec::new()))
            .await
            .unwrap();
        let first = stream.next().await.unwrap().unwrap();
        assert_eq!(first.delta_text, "partial");
        let second = stream.next().await.expect("the provider error is yielded");
        assert!(second.is_err());

        assert_eq!(
            budget.snapshot().cost_micros,
            5,
            "the measured usage replaces the upper-bound reservation"
        );
        assert!(!budget.cost_is_indeterminate());
        let records = sink
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert_eq!(records.len(), 1);
        assert!(!records[0].ok);
        assert!(records[0].error_kind.is_some());
    }

    #[tokio::test]
    async fn dropping_a_stream_after_usage_settles_the_measured_cost() {
        let sink = Arc::new(AccountingSink::default());
        let budget = Arc::new(BudgetTracker::new(phoenix_core::Budget::interactive()));
        let router = priced_stream_router(
            Arc::new(DroppableAfterUsageProvider),
            sink.clone(),
            budget.clone(),
        );
        let mut stream = router
            .stream(ChatRequest::new("priced", Vec::new()))
            .await
            .unwrap();
        let first = stream.next().await.unwrap().unwrap();
        assert!(first.usage.is_some());
        drop(stream);

        // The observation write is spawned from `Drop`; one yield lets the
        // immediate sink task run to completion.
        tokio::task::yield_now().await;
        assert_eq!(budget.snapshot().cost_micros, 5);
        assert!(!budget.cost_is_indeterminate());
        let records = sink
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].error_kind.as_deref(), Some("stream_dropped"));
    }
}
