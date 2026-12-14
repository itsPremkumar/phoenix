use async_trait::async_trait;
use phoenix_core::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationRow {
    pub id: String,
    pub name: String,
    pub schedule_json: String,
    pub payload_json: String,
    pub session_target: String,
    pub thread_id: Option<String>,
    pub enabled: bool,
    pub keep_after_run: bool,
    pub tools: String,
    pub model: Option<String>,
    pub delivery: String,
    pub delivery_url: Option<String>,
    pub owner_id: Option<String>,
    pub state_json: String,
    pub pacing_json: Option<String>,
    pub spec_json: Option<String>,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub consecutive_errors: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationRunRow {
    pub id: String,
    pub job_id: String,
    pub status: String,
    pub trigger: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub duration_ms: Option<i64>,
    pub output: Option<String>,
    pub error: Option<String>,
    pub silent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationReceiptRow {
    pub id: String,
    pub job_id: String,
    pub occurrence_at: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

/// A request to reserve one automation occurrence.
///
/// The caller owns schedule semantics: [`Self::next_run_at`] is the occurrence
/// the job must be armed for after this claim (computed from the job's declared
/// schedule), and [`Self::now`] is the claim instant. The repository owns the
/// atomic reservation: it advances the job, records the occurrence receipt and
/// reserves the run record in one transaction, so a crash after the claim can
/// never lose the tick.
#[derive(Debug, Clone, Copy)]
pub struct AutomationClaimRequest<'a> {
    pub job_id: &'a str,
    pub now: &'a str,
    pub next_run_at: Option<&'a str>,
    pub trigger: &'a str,
    /// How long a reservation stays owned without a heartbeat renewal.
    pub lease_seconds: i64,
    /// When true, only an enabled job whose occurrence is due is claimed. A
    /// manual claim may take a future occurrence and ignores `enabled`.
    pub due_only: bool,
}

/// One occurrence reserved by [`AutomationRepository::claim_automation_occurrence`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedAutomationOccurrence {
    /// The job row as it was before the claim (`next_run_at` = the occurrence).
    pub job: AutomationRow,
    pub occurrence_at: String,
    /// The occurrence the job was armed for by this claim.
    pub next_run_at: Option<String>,
    pub receipt_id: String,
    /// The durable run record reserved before dispatch.
    pub run: AutomationRunRow,
    /// True when an abandoned (expired-lease) claim was taken over with a new
    /// fence instead of a fresh occurrence being claimed.
    pub reclaimed: bool,
}

/// The result of one claim attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutomationClaim {
    /// The caller owns the occurrence and must execute it.
    Reserved(ClaimedAutomationOccurrence),
    /// The occurrence already reached a terminal state; the job was re-armed
    /// and nothing may execute. The existing run is returned when it exists.
    Consumed {
        job: AutomationRow,
        run: Option<AutomationRunRow>,
    },
    /// Another worker holds a live lease on the occurrence.
    InFlight(AutomationRunRow),
}

/// The outcome of a reserved occurrence, written with the attempt fence.
///
/// The fence is the run's `started_at` at reservation time: a worker whose
/// lease was reclaimed writes nothing, because the run no longer carries its
/// fence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationRunCompletion {
    pub run_id: String,
    pub receipt_id: String,
    pub fence: String,
    /// Terminal run status (`ok`, `error` or `skipped`).
    pub status: String,
    pub finished_at: String,
    pub duration_ms: i64,
    pub output: Option<String>,
    /// The execution error, or the delivery failure marker for a successful
    /// execution whose notification failed.
    pub error: Option<String>,
    pub silent: bool,
}

#[async_trait]
pub trait AutomationRepository: Send + Sync {
    async fn insert_automation(&self, job: &AutomationRow) -> Result<()>;
    async fn get_automation(&self, id: &str) -> Result<Option<AutomationRow>>;
    async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> Result<Vec<AutomationRow>>;
    async fn update_automation(&self, job: &AutomationRow) -> Result<bool>;
    async fn delete_automation(&self, id: &str) -> Result<bool>;
    /// Every enabled job whose `next_run_at` is due at `now`. Read-only: only
    /// [`Self::claim_automation_occurrence`] may advance the schedule.
    async fn list_due_automations(&self, now: &str, limit: usize) -> Result<Vec<AutomationRow>>;
    /// Atomically reserve one occurrence: advance the job's `next_run_at` to the
    /// caller-computed successor, record (or join) the occurrence receipt, and
    /// create or re-fence the durable run record before anything executes.
    async fn claim_automation_occurrence(
        &self,
        request: AutomationClaimRequest<'_>,
    ) -> Result<Option<AutomationClaim>>;
    /// Reclaim abandoned reservations: an occurrence whose lease expired is
    /// reserved again with a new fence, so a crash between claim and execution
    /// is recovered exactly once instead of losing the tick.
    async fn recover_automation_occurrences(
        &self,
        now: &str,
        older_than: &str,
        limit: usize,
    ) -> Result<Vec<ClaimedAutomationOccurrence>>;
    /// Extend the lease of a live reservation. Returns false when the fence was
    /// lost (the occurrence was reclaimed by another worker).
    async fn renew_automation_occurrence(
        &self,
        run_id: &str,
        receipt_id: &str,
        fence: &str,
        now: &str,
    ) -> Result<bool>;
    /// Record the terminal outcome of a reserved occurrence under its fence and
    /// close the receipt. Returns false when the attempt was superseded; a
    /// delivery failure is recorded on the successful run, never as a failure.
    async fn complete_automation_occurrence(
        &self,
        completion: &AutomationRunCompletion,
    ) -> Result<bool>;
    /// The run of a live reservation for `job_id`, if any.
    async fn find_in_flight_automation_run(&self, job_id: &str)
        -> Result<Option<AutomationRunRow>>;
    async fn insert_automation_run(&self, run: &AutomationRunRow) -> Result<()>;
    async fn update_automation_run(&self, run: &AutomationRunRow) -> Result<bool>;
    async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> Result<Vec<AutomationRunRow>>;
    async fn list_automation_runs_recent(&self, limit: usize) -> Result<Vec<AutomationRunRow>>;
    async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<AutomationReceiptRow>;
    async fn complete_automation_receipt(&self, id: &str) -> Result<bool>;
    async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<Option<AutomationReceiptRow>>;
}
