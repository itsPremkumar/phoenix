# Phoenix AI Agent — Complete Feature Master List

> **Purpose:** Master feature blueprint for Phoenix, a Rust-first, open-source autonomous AI agent platform. This document expands the Alpha/Phoenix vision into a comprehensive checklist covering memory, brain architecture, subagents, swarms, proactive behavior, graph engineering, tools, self-improvement, infrastructure, and user experience.
>
> **Status note:** This is a feature blueprint, not a claim that every feature is implemented. Some capabilities require external LLMs, local models, operating-system permissions, or additional infrastructure.

## 1. AI Memory System — Long-Term Agent Memory

Memory should be a dedicated subsystem, not just a collection of chat-history files. Phoenix should store, retrieve, update, consolidate, and forget information according to relevance, provenance, permissions, and retention policies.

### 1.1 Types of memory

- **Working memory**
  - Current prompt and active conversation context.
  - Current task state and intermediate results.
  - Active reasoning notes and temporary hypotheses.
  - Current tool calls and pending responses.
  - Context-window budget management.
  - Temporary scratchpad with configurable retention.
- **Short-term memory**
  - Recent conversations and tool outputs.
  - Current-session decisions and recent task results.
  - Recently encountered errors.
  - Temporary user preferences.
  - Unfinished tasks.
- **Long-term memory**
  - Persistent facts and knowledge.
  - User preferences and instructions.
  - Historical conversations and important summaries.
  - Project architecture and technical decisions.
  - Frequently used workflows.
  - Long-term goals, plans, and commitments.
- **Episodic memory**
  - What happened during a task or session.
  - Sequence of actions and observations.
  - Task successes and failures.
  - Timestamps and contextual information.
  - Outcomes, lessons learned, and causal relationships.
  - Replayable event histories.
- **Semantic memory**
  - General facts and concepts.
  - Entities, relationships, and definitions.
  - Technical documentation and code knowledge.
  - Domain-specific knowledge.
  - Knowledge extracted from conversations and files.
  - Confidence and source attribution for each fact.
- **Procedural memory**
  - How to perform a task.
  - Reusable workflows and step-by-step procedures.
  - Tool-use strategies.
  - Validated solutions to recurring problems.
  - Skills, playbooks, and automation recipes.
  - Recovery procedures for known failures.
- **Prospective memory**
  - Future intentions and commitments.
  - Pending tasks and reminders.
  - Conditions that should trigger an action.
  - Scheduled follow-ups.
  - Tasks waiting for user input or an external event.
- **Reflective memory**
  - Lessons from completed tasks.
  - Mistakes and their causes.
  - Successful strategies.
  - Changes in confidence.
  - Improvements to future planning.
  - Reflection summaries linked to evidence.
- **Social and collaboration memory**
  - Agent roles and capabilities.
  - Previous agent handoffs.
  - Team decisions and disagreements.
  - Shared discoveries.
  - Ownership of tasks and artifacts.
  - Communication history between agents.
- **Project memory**
  - Project goals, constraints, and requirements.
  - Repository structure and important files.
  - Architecture decisions and rationale.
  - Current implementation status.
  - Known bugs and technical debt.
  - Build, test, and deployment history.
- **Spatial and temporal memory**
  - File, directory, and repository relationships.
  - Event timelines.
  - Deadlines and dependencies.
  - Ordering of actions.
  - Time-sensitive facts and expiration dates.
- **Negative memory**
  - Approaches that failed.
  - Commands known to be unsafe.
  - Rejected solutions and reasons.
  - Repeated mistakes to avoid.
  - Outdated facts that must not be reused.
- **Confidence and uncertainty memory**
  - Confirmed facts versus assumptions.
  - Source reliability.
  - Conflicting information.
  - Unverified claims.
  - Confidence calibration and revalidation requirements.

### 1.2 Memory operations

- Automatic memory extraction from conversations, tasks, documents, and tool results.
- Memory importance scoring and prioritization.
- Semantic, keyword, exact-match, and hybrid retrieval.
- Temporal retrieval: what was true at a particular time.
- Context-aware retrieval based on the active task.
- Memory summarization and hierarchical compression.
- Duplicate detection and memory deduplication.
- Memory merging, correction, and version history.
- Memory consolidation across sessions.
- Entity resolution and relationship extraction.
- Memory decay and time-based expiration.
- Configurable retention and deletion policies.
- Contradiction detection and resolution.
- Retrieval of supporting evidence and original sources.
- Memory provenance and audit trails.
- Memory access control by user, project, agent, and group.
- Shared memory and private agent memory.
- Memory export, import, backup, and restoration.
- Memory health checks and integrity validation.
- Automatic reindexing after changes.
- Memory quality evaluation and retrieval testing.
- Memory poisoning and prompt-injection defenses.
- User-controlled memory review and correction.
- Sensitive-data filtering and redaction.

### 1.3 Advanced memory architecture

- Multi-layer memory: working, session, project, and global.
- Hierarchical memory: raw events → summaries → concepts.
- Graph memory for entities, facts, tasks, and dependencies.
- Vector memory for semantic similarity.
- Full-text memory for exact terms and names.
- Structured memory for typed facts and metadata.
- Event-sourced memory for reconstructing state changes.
- Temporal knowledge graphs.
- Memory federation across multiple agents.
- Memory isolation between unrelated projects.
- Contextual memory routing to the correct storage layer.
- Adaptive retrieval depth based on task complexity.
- Memory compression that preserves critical facts.
- Automatic detection of stale or obsolete knowledge.
- Memory provenance chains linking conclusions to evidence.
- Memory benchmarking for accuracy, recall, latency, and cost.

**Design principle:** Store raw evidence separately from extracted memories and summaries. An LLM-generated summary must never silently replace the original source of truth.

## 2. Core Brain and Cognitive Architecture

The brain is the central control system that decides what Phoenix should reason about, which model or agent to use, which tools to call, what to remember, and when a task is complete.

### 2.1 Cognitive systems

- **Perception system**
  - Understand user prompts and intent.
  - Analyze text, images, documents, audio, and video.
  - Detect context, ambiguity, constraints, and urgency.
  - Identify missing information.
  - Extract entities, relationships, and requested outcomes.
- **Reasoning system**
  - Multi-step reasoning.
  - Logical deduction and induction.
  - Abductive reasoning to generate likely explanations.
  - Causal reasoning.
  - Constraint-based reasoning.
  - Mathematical and symbolic reasoning.
  - Hypothesis generation and testing.
  - Counterexample generation.
  - Uncertainty estimation.
  - Evidence-based conclusions.
  - Multi-model reasoning when useful.
- **Planning system**
  - Convert goals into executable plans.
  - Break plans into tasks and subtasks.
  - Identify dependencies and critical paths.
  - Estimate time, model usage, and resource requirements.
  - Select tools, skills, and agents.
  - Plan alternative approaches.
  - Replan after errors or environmental changes.
  - Maintain checkpoints and recovery points.
  - Track progress against the original goal.
- **Decision system**
  - Rank possible actions.
  - Compare expected benefits, costs, risks, and uncertainty.
  - Decide when to act autonomously.
  - Decide when to ask the user.
  - Choose between local and remote models.
  - Choose single-agent or multi-agent execution.
  - Apply safety and permission policies before actions.
  - Record why important decisions were made.
- **Metacognition**
  - Assess whether the current approach is working.
  - Detect reasoning gaps.
  - Estimate confidence in conclusions.
  - Recognize insufficient evidence.
  - Monitor repeated mistakes.
  - Decide when to search, delegate, test, or stop.
  - Compare expected and actual task outcomes.
  - Trigger additional review for uncertain or high-impact results.
- **Action and execution system**
  - Execute tool calls.
  - Manage asynchronous operations.
  - Track task state and outputs.
  - Validate tool responses.
  - Handle failures, retries, and timeouts.
  - Preserve execution state after crashes.
  - Verify results before reporting completion.

### 2.2 Advanced thinking modes

- Fast response mode.
- Deep research mode.
- Deep reasoning mode.
- Coding and debugging mode.
- Planning mode.
- Autonomous execution mode.
- Multi-agent debate mode.
- Research-and-evidence mode.
- Verification and audit mode.
- Creative exploration mode.
- Cost-saving mode.
- Local-only privacy mode.
- High-reliability mode.
- Recovery mode.
- Continuous improvement mode.

### 2.3 Brain orchestration

- Central orchestrator with modular cognitive subsystems.
- Event-driven task processing.
- State machine for every agent and task.
- Workflow graphs with conditional branches.
- Persistent execution checkpoints.
- Context assembly from memory and current state.
- Model and agent selection based on task requirements.
- Tool-selection and skill-selection policies.
- Interruptible execution.
- Priority queues and deadlines.
- Cancellation and graceful shutdown.
- Parallel and sequential execution.
- Result aggregation and conflict resolution.
- Structured outputs and typed internal messages.
- Distributed execution with local-first defaults.
- Traceable decisions and reproducible runs.

## 3. Subagent System — Specialized AI Workers

A subagent is a specialized agent that receives a task, works within defined permissions and context, and returns a structured result to the parent agent.

### 3.1 Agent types

- Planner agent — creates plans, subtasks, and dependencies.
- Research agent — searches the web, documents, repositories, and evidence.
- Coding agent — writes and modifies source code.
- Architecture agent — designs system components and interfaces.
- Debugging agent — identifies root causes and reproduces bugs.
- Testing agent — writes and executes tests.
- Code-review agent — reviews correctness, maintainability, and security.
- Security agent — audits permissions, vulnerabilities, and unsafe actions.
- Memory agent — extracts, retrieves, consolidates, and evaluates memories.
- Knowledge-graph agent — maintains entities, relationships, and graph queries.
- Documentation agent — generates and updates documentation.
- Browser agent — navigates websites and performs permitted browser tasks.
- Terminal agent — runs approved shell commands.
- Data-analysis agent — analyzes datasets and produces reports.
- Database agent — inspects schemas, develops queries, and validates migrations.
- DevOps agent — handles builds, CI, deployment, and infrastructure.
- UI/UX agent — analyzes layouts, accessibility, and user flows.
- Frontend and backend agents — specialize in their respective application layers.
- Research-verification agent — independently checks claims and sources.
- Critic agent — challenges assumptions and identifies weaknesses.
- Judge/evaluator agent — scores outputs against explicit acceptance criteria.
- Recovery agent — diagnoses failed jobs and attempts safe recovery.
- Monitor agent — watches health, progress, resource use, and alerts.
- Coordinator agent — coordinates multiple workers and resolves handoffs.
- Personal assistant agent — manages approved reminders, tasks, and preferences.

### 3.2 Subagent lifecycle

- Create an agent from a template or custom specification.
- Define its name, role, objective, instructions, and boundaries.
- Assign a model, fallback model, and inference settings.
- Assign skills, tools, MCP servers, and permissions.
- Provide only the necessary task context.
- Give access to relevant private or shared memories.
- Set budget, token, time, and concurrency limits.
- Start, pause, resume, cancel, or terminate the agent.
- Track state: idle, planning, running, waiting, blocked, failed, completed.
- Capture logs, outputs, tool calls, and resource consumption.
- Return a typed result to the parent.
- Validate the result before accepting it.
- Retry, reassign, or escalate failed work.
- Persist resumable state across application restarts.
- Record performance and lessons for future assignments.

### 3.3 Advanced subagent features

- Dynamic subagent creation based on task complexity.
- Recursive delegation with maximum depth limits.
- Specialist discovery through capability matching.
- Agent templates and reusable agent profiles.
- Per-agent `SOUL.md`, `SKILL.md`, instructions, and memory.
- Per-agent model, tools, and permission configuration.
- Agent versioning and rollback.
- Agent cloning and configuration inheritance.
- Temporary ephemeral agents for isolated tasks.
- Persistent agents for long-running projects.
- Agent capability scoring based on measured performance.
- Agent reputation based on validated outcomes.
- Context handoff summaries.
- Cross-agent artifact sharing.
- Deadlock detection.
- Duplicate-task detection.
- Conflict and ownership resolution.
- Agent health checks and watchdogs.
- Agent restart and recovery.
- Resource quotas and backpressure.
- Human approval for sensitive actions.
- Audit trails for every consequential action.

## 4. Multi-Agent Swarm Intelligence

A swarm is a coordinated group of agents. It should coordinate ownership, dependencies, shared knowledge, communication, verification, and resource use—not merely launch many LLM calls.

### 4.1 Swarm topologies

- Leader–worker: one coordinator delegates work to specialists.
- Hierarchical swarm: coordinator → team leads → subagents.
- Peer-to-peer: agents exchange findings directly.
- Blackboard architecture: agents contribute to shared task state and artifacts.
- Pipeline: agents process successive stages.
- Map–reduce: workers process independent chunks; a reducer combines results.
- Fan-out/fan-in: parallel research followed by synthesis.
- Debate swarm: agents develop and challenge competing answers.
- Council swarm: multiple experts evaluate a decision.
- Evaluator–optimizer: one agent produces an output, another improves it.
- Dynamic swarm: agents and topology change according to the task.
- Event-driven swarm: agents react to messages, state changes, or external events.
- Federated swarm: independent agent runtimes cooperate through defined protocols.

### 4.2 Swarm orchestration

- Automatic swarm creation for suitable tasks.
- Automatic choice of topology.
- Task decomposition and dependency graphs.
- Parallel task scheduling.
- Agent capability-based routing.
- Shared task board and artifact registry.
- Distributed locks and task leases.
- Ownership and assignment tracking.
- Dependency-aware scheduling.
- Work stealing when workers become idle.
- Load balancing.
- Priority and deadline scheduling.
- Concurrency limits.
- Budget-aware worker allocation.
- Failure detection and task reassignment.
- Retry policies and idempotent operations.
- Duplicate work prevention.
- Partial-result aggregation.
- Consensus and disagreement handling.
- Quorum-based decisions for selected high-impact tasks.
- Final synthesis and independent verification.
- Swarm shutdown and cleanup.

### 4.3 Swarm communication

- Structured agent messages.
- Request, response, broadcast, and event messages.
- Direct agent-to-agent communication.
- Parent–child task communication.
- Shared memory notifications.
- Task offers and capability announcements.
- Handoff and delegation messages.
- Progress reports and blocker alerts.
- Cancellation and interruption messages.
- Message priorities and expiration.
- Correlation IDs and trace IDs.
- Message deduplication.
- Delivery acknowledgement.
- Durable message queues.
- Communication access controls.
- Schema validation.
- Conflict detection and resolution.

### 4.4 Swarm quality control

- Independent verification of critical results.
- Cross-agent evidence checking.
- Reviewer agents separated from implementers.
- Contradiction detection between worker outputs.
- Consensus confidence with recorded dissent.
- Automatic escalation when evidence is weak.
- Tests before accepting code changes.
- Provenance tracking for each conclusion.
- Detection of collusion or correlated model errors.
- Swarm-wide performance and cost metrics.

### 4.5 Swarm memory

- Private memory for every worker.
- Shared project memory.
- Shared task state.
- Swarm-wide discoveries and lessons.
- Memory scopes and access policies.
- Concurrent-write conflict handling.
- Provenance for contributions.
- Knowledge graph updates from validated findings.
- Shared memory cache invalidation.
- Agent-specific retrieval filters.
- Automatic publication of reusable learnings.
- Protection against one agent poisoning shared memory.

## 5. Bot Modes and Agent Operating Modes

Phoenix should support multiple operating modes, each defining how the agent plans, delegates, executes, and verifies work.

- **Chat mode:** direct question-and-answer, optional memory retrieval, minimal tool use unless needed.
- **Assist mode:** suggests plans and actions; requests permission before execution.
- **Plan mode:** builds a task tree, identifies dependencies and acceptance criteria, and waits for approval when configured.
- **Agent mode:** independently selects tools and performs tasks within permissions.
- **Autopilot mode:** plans, delegates, executes, monitors, and verifies a goal; recovers from permitted failures and requests approval at safety boundaries.
- **Bot mode:** runs a specialized, reusable workflow with defined triggers, input/output schemas, and execution policy.
- **Swarm mode:** coordinates multiple agents for parallel or collaborative work.
- **Research mode:** searches multiple sources, tracks claims and evidence, and reconciles conflicts.
- **Coding mode:** inspects the repository, plans edits, implements changes, tests, and reviews.
- **Debug mode:** reproduces failures, collects diagnostics, and tests root-cause hypotheses.
- **Background mode:** runs long tasks asynchronously, preserves checkpoints, and reports progress.
- **Watch mode:** monitors selected files, processes, services, or conditions and reacts to permitted events.
- **Scheduled mode:** executes approved tasks on a schedule with missed-run handling and duplicate prevention.
- **Recovery mode:** diagnoses unhealthy components and executes approved repair procedures.
- **Council mode:** asks multiple agents to evaluate a decision and synthesizes findings with disagreements recorded.
- **Self-improvement mode:** evaluates outcomes and tests proposed changes in isolation before promotion.
- **Local-only mode:** uses configured local models and tools and blocks unauthorized external transmission.
- **Safe mode:** restricts tools, permissions, concurrency, and autonomous actions.

## 6. Proactive AI System

Phoenix should detect useful opportunities and emerging problems instead of waiting for every instruction. Proactive behavior must be configurable and permission-aware.

### 6.1 Proactive triggers

- Scheduled time and recurring schedules.
- File creation or modification.
- Git commits, branches, pull requests, and CI failures.
- Application or service health changes.
- Task deadlines and overdue tasks.
- Failed tests or builds.
- Resource usage thresholds.
- New documents or knowledge sources.
- Changes in monitored websites or APIs.
- New messages from approved integrations.
- Task inactivity or stalled execution.
- Memory conflicts or stale information.
- Changes to project requirements.
- Explicit user-defined conditions.
- Completion of a dependent task.
- New information that invalidates a previous conclusion.

### 6.2 Proactive actions

- Suggest the next useful action.
- Detect unfinished work.
- Identify blockers and propose resolutions.
- Prepare a task plan when a goal is incomplete.
- Detect regressions and propose fixes.
- Alert about expiring deadlines.
- Summarize important project changes.
- Update project status and documentation.
- Refresh stale memory when justified.
- Find relevant skills for a task.
- Recommend a more suitable model or tool.
- Detect repeated manual workflows and propose automation.
- Alert on authorized monitoring events.
- Resume interrupted work.
- Produce periodic project reports.
- Ask focused questions when blocked.

### 6.3 Proactive control system

- Trigger registry and event subscriptions.
- Rules engine and condition evaluator.
- Event deduplication and cooldowns.
- Priority and urgency scoring.
- User quiet hours and notification preferences.
- Rate limits and action budgets.
- Risk classification.
- Approval requirements by action type.
- Notification channels.
- Action simulation or dry-run mode.
- Rollback and recovery plans.
- Full logs of trigger, decision, and outcome.
- Detection of repetitive or low-value proactive actions.
- Easy pause, disable, and revoke controls.

**Safety rule:** Phoenix should be proactive in detecting and recommending. External communication, destructive changes, purchases, and security-sensitive operations should require the appropriate permissions and approval.

## 7. Graph Engineering and Knowledge Graph Brain

Graph engineering should be a first-class subsystem in Phoenix. It provides a structured representation of entities, relationships, tasks, dependencies, evidence, workflows, and causality.

### 7.1 Graph types

- **Knowledge graph:** facts, concepts, entities, and relationships.
- **Temporal knowledge graph:** facts with validity periods and history.
- **Memory graph:** connections between remembered events and facts.
- **Task graph:** goals, tasks, subtasks, and dependencies.
- **Workflow graph:** executable steps, branches, and loops.
- **Agent graph:** agents, capabilities, ownership, and communication.
- **Code graph:** symbols, modules, imports, callers, and dependencies.
- **Causal graph:** possible causes, effects, and supporting evidence.
- **Decision graph:** alternatives, criteria, decisions, and rationale.
- **Provenance graph:** claims linked to sources and verification.
- **Skill graph:** skills, prerequisites, and compatible tools.
- **Resource graph:** files, services, models, APIs, and infrastructure.
- **Conversation graph:** people, topics, decisions, and references.
- **Event graph:** state transitions and ordered events.
- **Multimodal graph:** relationships between text, images, audio, and video entities.

### 7.2 Graph operations

- Entity and relationship extraction.
- Entity deduplication and resolution.
- Typed nodes and typed edges.
- Edge direction and relationship semantics.
- Temporal validity and historical queries.
- Multi-hop traversal.
- Neighborhood and path queries.
- Shortest-path and dependency analysis.
- Community and cluster detection.
- Centrality and influence analysis.
- Causal-chain exploration.
- Graph-based retrieval augmented generation (GraphRAG).
- Vector search combined with graph traversal.
- Contradiction and orphan-node detection.
- Graph pruning and archival.
- Incremental graph updates.
- Graph versioning and snapshots.
- Graph integrity constraints.
- Provenance and confidence on relationships.
- Graph visualization and interactive exploration.

### 7.3 Graph-driven intelligence

- Discover indirect relationships between facts.
- Identify hidden task dependencies.
- Trace why a decision was made.
- Find the origin of an incorrect answer.
- Discover reusable skills from successful task sequences.
- Identify agents with complementary capabilities.
- Predict potential dependency failures.
- Detect circular task dependencies.
- Find duplicate work across agents.
- Explain how evidence supports a conclusion.
- Track changes to architecture over time.
- Use graph structure to route tasks without unnecessary LLM calls.

### 7.4 Workflow graphs

- Conditional branches.
- Parallel branches and joins.
- Loops with termination criteria.
- Retry and error branches.
- Human-approval nodes.
- Checkpoint and resume nodes.
- Subworkflow invocation.
- Dynamic graph construction.
- Typed inputs and outputs.
- Node-level permissions and timeouts.
- Execution replay.
- Graph validation before execution.
- Visualization of live execution state.

## 8. Skill System and Self-Created Capabilities

Skills should let Phoenix acquire reusable procedures without rewriting its entire core.

### 8.1 Skill types

- Coding, research, browser automation, shell, and terminal skills.
- Database, Git, GitHub, testing, and debugging skills.
- Documentation, data-analysis, and deployment skills.
- Security auditing, memory management, and agent orchestration skills.
- Domain-specific and user-created custom skills.
- Project-specific and shared team skills.
- Temporary task-specific skills.

### 8.2 Skill lifecycle

- Discover skills from configured registries.
- Search repositories and skill catalogs.
- Inspect descriptions, dependencies, and permissions.
- Evaluate relevance to the current task.
- Verify license and provenance.
- Inspect source code and installation instructions.
- Scan for malicious instructions and unsafe commands.
- Install into an isolated environment.
- Validate prerequisites.
- Run tests and example tasks.
- Version and update skills.
- Roll back broken updates.
- Enable, disable, export, or remove skills.
- Record success rate and task applicability.
- Detect duplicate or conflicting skills.
- Promote successful workflows into reusable skills.

### 8.3 Self-created skills

- Detect a recurring task pattern.
- Extract a procedure from successful execution traces.
- Generate a draft `SKILL.md`.
- Define inputs, outputs, prerequisites, and failure handling.
- Generate scripts or helper tools when needed.
- Create test fixtures.
- Test against past tasks and held-out cases.
- Review permissions and security.
- Publish only after validation and policy checks.
- Monitor performance after deployment.
- Deprecate ineffective skills.

### 8.4 Skill registry

- Local filesystem registry.
- Project-level registry.
- Shared workspace registry.
- Optional remote registries.
- Search and semantic discovery.
- Skill dependencies and compatibility.
- Version pinning.
- License metadata.
- Integrity checks and checksums.
- Trusted publisher or source records.
- Installation history.
- Usage statistics.
- Update notifications.
- Reproducible skill environments.

## 9. Tools, MCP, A2A and Code Execution

### 9.1 Native tools

- File read, write, edit, search, and patch.
- Directory traversal and repository inspection.
- Shell commands and scripts.
- Git status, diff, commit, branch, and merge operations.
- Build and test runners.
- Debugger integration.
- Browser navigation and interaction.
- HTTP requests and API clients.
- Database queries and schema inspection.
- JSON, CSV, XML, YAML, Markdown, and document processing.
- Image and document analysis.
- Local process management.
- Scheduling and notifications.
- System diagnostics.
- Screenshot capture and UI verification.

### 9.2 Tool infrastructure

- Typed tool schemas.
- Input validation.
- Tool registry and capability discovery.
- Dynamic tool selection.
- Tool permission policies.
- Execution timeouts.
- Cancellation.
- Retry and backoff policies.
- Output-size limits.
- Structured error responses.
- Tool result caching.
- Tool execution tracing.
- Idempotency and duplicate-call prevention.
- Sandboxed execution.
- Tool versioning.
- Tool health checks.
- Per-agent tool allowlists.
- Secret redaction in logs.

### 9.3 Protocol integrations

- MCP client support.
- Optional MCP server support.
- A2A-compatible agent communication.
- OpenAPI-based tool generation.
- Standard HTTP APIs.
- Webhooks and event subscriptions.
- Language-server integration.
- Git and CI integrations.
- Optional messaging-platform integrations.
- Extensible transport adapters.

### 9.4 Advanced code execution

- Isolated workspace per task.
- Temporary worktrees or branches.
- Sandboxed shell execution.
- Container-based execution when available.
- Resource and time limits.
- Network restrictions.
- Explicit approval for risky commands.
- Before-and-after file snapshots.
- Automatic diff inspection.
- Test execution after changes.
- Static analysis and formatting.
- Build verification.
- Screenshot-based UI verification.
- Rollback on failed validation.
- Reproducible execution logs.

## 10. LLM and Model Intelligence

### 10.1 Provider support

- Local Ollama models.
- OpenAI-compatible APIs.
- Cloud model providers.
- Configurable inference endpoints.
- Optional hosted inference.
- Local embedding models.
- Reranking models.
- Vision models.
- Speech recognition and synthesis models.
- Models specialized for coding, research, and reasoning.

### 10.2 Model registry

For each model, track:

- Provider and model identifier.
- Context-window size.
- Supported modalities.
- Tool-calling capability.
- Structured-output capability.
- Reasoning capability where supported.
- Maximum input and output tokens.
- Latency and observed reliability.
- Pricing or free-tier limits.
- Rate limits and usage resets.
- Local hardware requirements.
- Quantization and memory requirements.
- Availability and health.
- License and usage restrictions where relevant.

### 10.3 Intelligent model routing

- Route tasks by capability rather than model name alone.
- Select a small model for simple tasks.
- Select stronger reasoning models for complex tasks.
- Use coding models for repository changes.
- Use vision models for image tasks.
- Route sensitive tasks to approved local models.
- Use embeddings and rerankers for retrieval.
- Compare cost, latency, quality, and reliability.
- Benchmark models on Phoenix's own task suite.
- Cache suitable reusable results.
- Respect rate limits and provider budgets.
- Track provider outages.
- Support user-pinned model choices.
- Allow explicit fallback policies.
- Never silently switch to a model with incompatible capabilities.
- Record which model produced each result.

### 10.4 Advanced model workflows

- Model ensembles.
- Multi-model critique.
- Independent answer verification.
- Debate followed by evidence-based synthesis.
- Teacher–student task decomposition.
- Model-assisted structured extraction.
- Adaptive inference settings.
- Prompt templates and versioning.
- Provider-specific request adapters.
- Token and latency instrumentation.
- Quality-versus-cost evaluation.
- Optional local model fine-tuning workflows, where hardware permits.

## 11. Research, Web Search and Evidence Intelligence

- Search query generation.
- Multi-query research.
- Search result deduplication.
- Domain and source filtering.
- Primary-source prioritization.
- Page extraction and document parsing.
- Browser-based research.
- Repository and code search.
- PDF and technical-document analysis.
- Claim extraction.
- Citation mapping.
- Source credibility assessment.
- Publication-date checking.
- Cross-source corroboration.
- Contradiction detection.
- Evidence tables.
- Research plans and subquestions.
- Search-depth control.
- Research stop criteria.
- Fact-checking before final synthesis.
- Citation preservation through agent handoffs.
- Freshness checks for time-sensitive facts.
- Distinguishing source claims from Phoenix's inferences.
- Research memory and reusable source indexes.
- Final answers with traceable evidence.

## 12. Self-Improvement, Self-Evolution and RSI

RSI here means recursive self-improvement: a system that proposes, tests, and selectively adopts improvements to its own capabilities. It should be an experimental process, not unrestricted self-modification.

### 12.1 Improvement loop

- Collect execution traces and outcomes.
- Identify recurring failure patterns.
- Categorize failures by root cause.
- Analyze successful and unsuccessful trajectories.
- Generate improvement hypotheses.
- Propose prompt, skill, tool, or workflow changes.
- Create isolated experiments.
- Evaluate on a fixed benchmark.
- Compare with the existing baseline.
- Test regressions and security boundaries.
- Require approval for protected changes.
- Promote improvements only if acceptance criteria pass.
- Version all changes.
- Roll back regressions.
- Track improvement over time.

### 12.2 Improvement targets

- Better task decomposition.
- Better memory retrieval.
- Better agent routing.
- Better skill discovery.
- More reliable tool use.
- Fewer repeated mistakes.
- Improved code quality.
- Better research accuracy.
- Improved model selection.
- Lower latency and cost.
- Improved recovery.
- Better test coverage.
- Reduced unnecessary delegation.
- Improved planning accuracy.
- Better confidence calibration.

### 12.3 Advanced evolution features

- Automated benchmark generation with human-reviewed gold cases.
- A/B testing of agent strategies.
- Evolutionary search over workflow configurations.
- Candidate skill generation and evaluation.
- Automated prompt optimization.
- Strategy selection based on prior outcomes.
- Regression detection.
- Evaluation of memory policies.
- Longitudinal performance tracking.
- Reproducible experiment records.
- Change approval and rollback.
- Separation of experiment, staging, and production.
- Protected core and permission boundaries.
- Tamper-evident audit logs for sensitive changes.

**Non-negotiable:** Phoenix must not modify its production security policies, authorization boundaries, or protected runtime without required approval and validation.

## 13. Task, Goal and Project Management

This subsystem powers Phoenix's autopilot: the user defines an outcome, and Phoenix organizes and executes the work.

### 13.1 Goal management

- Create goals from natural-language prompts.
- Define measurable success criteria.
- Set deadlines, priorities, and budgets.
- Convert goals into plans and tasks.
- Break tasks into nested subtasks.
- Identify prerequisites and blockers.
- Assign work to agents, bots, or swarms.
- Track completion and evidence.
- Replan when requirements change.
- Maintain a history of goal revisions.
- Pause, resume, cancel, or archive goals.
- Generate progress summaries.
- Detect abandoned and stalled goals.
- Support recurring goals.
- Support multiple concurrent projects.

### 13.2 Task execution

- Task queues and scheduling.
- Dependency-aware execution.
- Kanban and list views.
- Task ownership.
- Acceptance criteria.
- Checklists and milestones.
- Due dates and reminders.
- Retry policies.
- Failure and escalation states.
- Task-level logs and artifacts.
- Checkpoints and resumability.
- Human approval gates.
- Automatic verification.
- Task result summaries.
- Duplicate-task detection.
- Cross-project dependency tracking.

### 13.3 Project understanding

- Repository discovery.
- Architecture and dependency mapping.
- Requirements extraction.
- TODO and FIXME discovery.
- Test coverage analysis.
- Technical debt tracking.
- Bug and issue tracking.
- Change history.
- Documentation freshness checks.
- Build and deployment status.
- Project-specific memory.
- Automatic project handoff summaries.
- Onboarding summaries for new agents.
- Project health reports.

## 14. Second Brain and Personal Knowledge Management

A second brain is the user-facing knowledge system that connects notes, documents, projects, conversations, decisions, tasks, and memories.

- Capture information from conversations.
- Import documents, notes, and code repositories.
- Organize knowledge by topic and project.
- Automatically tag and categorize information.
- Extract people, organizations, technologies, and concepts.
- Connect related notes using graph edges.
- Generate summaries and topic overviews.
- Search across all indexed information.
- Answer questions with source citations.
- Maintain personal knowledge and project knowledge separately.
- Build topic maps and concept maps.
- Identify gaps and contradictions.
- Track evolving opinions and decisions.
- Link decisions to their rationale and outcomes.
- Connect notes to tasks and goals.
- Create knowledge timelines.
- Generate daily and weekly digests.
- Surface relevant knowledge proactively.
- Detect stale notes and outdated documentation.
- Support backlinks and related-note recommendations.
- Import and export Markdown.
- Support offline-first access.
- Preserve original source documents.
- Offer user-controlled retention and deletion.
- Provide graph visualization and semantic search.

### Advanced second-brain capabilities

- Knowledge consolidation from multiple sources.
- Automatic concept extraction.
- Personal knowledge graph.
- Project-specific knowledge graphs.
- Temporal knowledge queries.
- Knowledge provenance and confidence.
- Contradiction resolution workflows.
- Agent-assisted research notebooks.
- Evidence-linked notes.
- Authorized meeting and task summaries.
- Cross-project knowledge discovery with privacy controls.
- Spaced repetition for learning, when desired.
- User-controlled knowledge publication.
- Automatic generation of documentation from verified project knowledge.

## 15. Context Engineering and Context-Window Management

Memory stores knowledge; context engineering determines which information the model actually receives for the current decision.

- Context assembly from system instructions, task state, and memory.
- Dynamic retrieval by task type.
- Token-budget allocation.
- Priority-based context selection.
- Conversation summarization.
- Hierarchical context compression.
- Relevance filtering.
- Duplicate context removal.
- Source and citation preservation.
- Context-window overflow detection.
- Tool-output truncation with retained references.
- On-demand file and code loading.
- Context handoff between agents.
- Context isolation between users and projects.
- Separate instructions, observations, and untrusted content.
- Context freshness validation.
- Rebuild context after task changes.
- Track which memories were actually used.
- Evaluate whether retrieved context improved outcomes.
- Prevent important constraints from being lost during compression.

## 16. Knowledge Retrieval, RAG and Hybrid Search

- Semantic vector search.
- Full-text search.
- Exact keyword search.
- Fuzzy matching.
- Metadata-filtered retrieval.
- Hybrid vector and lexical retrieval.
- Cross-encoder reranking.
- Graph-enhanced retrieval.
- Multi-query retrieval.
- Query rewriting.
- Query decomposition.
- Parent-child document retrieval.
- Chunking based on document structure.
- Code-aware chunking.
- Document-level summaries.
- Citation-preserving retrieval.
- Temporal and source filters.
- Duplicate detection.
- Retrieval caching.
- Indexing and incremental updates.
- Embedding model version management.
- Retrieval evaluation datasets.
- Precision, recall, and ranking metrics.
- Access-control filtering before context assembly.
- Grounded-answer checks.
- Graceful handling of missing evidence.

## 17. Multimodal Intelligence

- Text understanding and generation.
- Image understanding.
- Screenshot analysis.
- PDF and document understanding.
- Audio transcription.
- Speech input and output.
- Video summarization.
- Frame extraction and visual analysis.
- OCR and structured data extraction.
- Code screenshot interpretation.
- Diagrams and flowchart interpretation.
- Multimodal search and retrieval.
- Linking visual evidence to text memories.
- Tool routing based on modality.
- Optional local inference for supported modalities.
- Clear capability checks when a model cannot process an input.

## 18. Computer Use and Desktop Automation

- Browser control.
- Website interaction.
- Form filling.
- Navigation and search.
- Desktop UI automation.
- Keyboard and mouse actions.
- Screenshot capture.
- UI element identification.
- Accessibility-tree inspection where supported.
- Terminal and IDE interaction.
- Application launching and monitoring.
- Workflow recording and replay.
- UI state verification after actions.
- Recovery from unexpected dialogs.
- Coordinate-independent interaction where possible.
- Confirmation before sensitive or irreversible actions.
- Per-application permissions.
- Secure handling of login sessions.
- Audit logs and action screenshots.
- Human takeover and emergency stop.

## 19. Coding Agent and Software Engineering Intelligence

- Repository indexing.
- Architecture discovery.
- Dependency analysis.
- Symbol and reference search.
- Code generation and editing.
- Multi-file refactoring.
- Test generation.
- Unit, integration, and end-to-end testing.
- Compiler diagnostics.
- Static analysis and linting.
- Formatting and type checking.
- Bug reproduction.
- Root-cause analysis.
- Dependency and vulnerability audits.
- Performance profiling.
- Code review.
- Documentation generation.
- Git worktree isolation.
- Branch and commit management.
- Pull request preparation.
- CI integration.
- Build and deployment validation.
- Screenshot and UI testing.
- Regression detection.
- Rollback of unsuccessful changes.
- Long-running implementation tasks.
- Parallel coding with controlled file ownership.
- Independent review of agent-generated changes.

## 20. Database and Storage Intelligence

Phoenix's storage layer should support the brain, task execution, agents, and graph without forcing every data type into the same representation.

### Storage capabilities

- Durable task and workflow state.
- Typed memory records.
- Relational entities and metadata.
- Graph nodes and relationships.
- Vector embeddings.
- Full-text indexes.
- Append-only event histories.
- Blob and artifact storage.
- Configuration and secrets references.
- Audit logs.
- Transactional updates.
- Concurrent-write handling.
- Schema migrations.
- Backup and restore.
- Export and import.
- Encryption at rest where supported.
- Access control and tenant/project isolation.
- Data integrity validation.
- Retention and deletion policies.

### Phoenix database design

- Use a transactional system of record for critical task and agent state.
- Use graph capabilities for interconnected knowledge and relationships.
- Use vector indexes for semantic retrieval where needed.
- Use full-text indexes for exact and lexical search.
- Store large files and binary artifacts separately from ordinary metadata.
- Preserve source provenance across storage layers.
- Avoid duplicated sources of truth.
- Define clear ownership for each type of data.
- Use a consistent abstraction layer so storage backends can evolve.

For SurrealDB or any other candidate, validate actual graph, transaction, indexing, local-deployment, and concurrency capabilities against Phoenix's workload before making it the only storage backend.

## 21. Security, Permissions and Trust

- Authentication and session management.
- Role-based access control.
- Fine-grained tool permissions.
- Per-agent capabilities.
- Project and workspace isolation.
- Secret and credential protection.
- Environment-variable redaction.
- Encryption in transit.
- Encryption at rest where supported.
- Prompt-injection detection and mitigation.
- Untrusted document and web-content isolation.
- Skill and MCP server vetting.
- Dependency and supply-chain scanning.
- Sandboxed code execution.
- Filesystem boundaries.
- Network egress restrictions.
- Command allowlists and denylists.
- Approval for destructive actions.
- Least-privilege execution.
- Audit trails.
- Sensitive-data detection.
- Memory access policies.
- Shared-memory poisoning defenses.
- Rate limits and quotas.
- Safe logging.
- Security tests and red-team scenarios.
- Emergency stop.
- Recovery and rollback.
- Policy versioning and enforcement.

## 22. Reliability, Self-Healing and Runtime Management

- Process and service health checks.
- Startup validation.
- Dependency readiness checks.
- Watchdog supervision.
- Automatic restart with bounded retries.
- Exponential backoff and cooldown.
- Crash-loop detection.
- Persistent task recovery.
- Checkpoint restoration.
- Stalled-agent detection.
- Queue health monitoring.
- Provider connectivity checks.
- Database health monitoring.
- Disk and memory pressure alerts.
- Resource-aware scheduling.
- Log rotation.
- Structured logs.
- Crash reports.
- Error classification.
- Automatic diagnostic bundles.
- Safe recovery playbooks.
- Circuit breakers.
- Graceful degradation with explicit status.
- Controlled shutdown.
- Database migrations and recovery checks.
- Upgrade validation.
- Rollback to a previous version.
- Startup and recovery tests.
- No silent loss of task state.

## 23. Observability, Debugging and Evaluation

- Centralized logs.
- Distributed tracing.
- Task and agent timelines.
- Tool-call traces.
- LLM request and response metadata.
- Token, latency, and cost metrics.
- Model and provider error rates.
- Memory retrieval traces.
- Context assembly diagnostics.
- Workflow graph visualization.
- Swarm communication traces.
- Failure reproduction.
- Correlation IDs.
- Health dashboard.
- Resource utilization.
- Alerts and notifications.
- Evaluation datasets.
- Regression test suites.
- Task success rates.
- Tool success rates.
- Memory retrieval quality.
- Citation correctness.
- Agent coordination overhead.
- Human evaluation.
- Benchmark history.
- Experiment comparisons.
- Exportable diagnostic reports.

## 24. Desktop App, UI and User Experience

- Native-feeling desktop application.
- Next.js and TypeScript frontend with Rust backend.
- Optional Electron or another suitable desktop shell.
- Chat interface.
- Goal and autopilot dashboard.
- Task and Kanban views.
- Subagent and swarm monitoring.
- Live workflow graph.
- Memory explorer.
- Knowledge graph explorer.
- Skill registry.
- Model and provider settings.
- Tool and MCP management.
- Project and workspace manager.
- Terminal and log viewer.
- File and artifact browser.
- Notifications and approvals.
- Resource and health dashboard.
- Search across conversations and tasks.
- Per-agent configuration.
- Conversation and project history.
- Responsive layouts.
- Dark and light themes.
- Keyboard shortcuts and slash commands.
- Streaming responses.
- Cancellation and pause controls.
- Progress indicators.
- Clear failure and recovery states.
- Accessibility.
- Exportable reports.
- Optional local web dashboard.

### Important UI screens

- Home and overview.
- Chat.
- Goals and autopilot.
- Tasks and Kanban.
- Agents and subagents.
- Swarms and teams.
- Memory and second brain.
- Knowledge graph.
- Skills and tools.
- Models and providers.
- Projects and repositories.
- Schedules and proactive rules.
- Logs, traces, and debugging.
- Security and permissions.
- Settings, backup, and updates.

## 25. Integrations and Extensibility

- MCP clients and optional server capabilities.
- A2A communication.
- GitHub and Git hosting.
- GitLab and other code platforms.
- IDEs and language servers.
- Local files and repositories.
- Terminal environments.
- Browsers.
- Databases.
- CI/CD pipelines.
- Issue trackers.
- Documentation platforms.
- Messaging integrations.
- Notification services.
- Webhooks.
- OpenAPI services.
- Local model runtimes.
- Cloud model providers.
- Plugin and extension SDK.
- Custom tool development.
- Agent templates.
- Versioned extension APIs.
- Compatibility checks.
- Extension sandboxing and permission review.

## 26. Resource Efficiency and Local-First Operation

- CPU, RAM, GPU, and disk monitoring.
- Model memory estimation.
- Concurrent inference limits.
- Lazy loading of optional subsystems.
- Model unloading when idle.
- Resource-aware task scheduling.
- Small-model routing for lightweight tasks.
- Background queue throttling.
- Context and token budgeting.
- Cache limits and eviction.
- Incremental indexing.
- Batched embedding generation.
- Efficient serialization.
- Bounded queues and backpressure.
- Configurable worker pools.
- Local model support through available runtimes.
- Explicit cloud versus local routing.
- Network-free operation for supported workflows.
- Disk usage reports.
- Storage cleanup policies.
- Benchmarking on low-resource hardware.
- Graceful handling of unavailable GPU or memory.
- No requirement to run every agent simultaneously.

## 27. Deployment, Updates and Portability

- Windows-first desktop deployment.
- Optional Linux and macOS support.
- Local development mode.
- Docker-based deployment where useful.
- Configurable service ports.
- Environment validation.
- Install and uninstall support.
- Startup on login as an opt-in feature.
- Background service mode.
- Scheduled health checks.
- Self-update checks.
- Signed or verified releases where available.
- Update staging and rollback.
- Database migration management.
- Configuration backup.
- Workspace restoration.
- Portable project export.
- Version compatibility checks.
- Offline installation support where practical.
- Installation and recovery diagnostics.

## 28. Notifications, Scheduling and Event Automation

- Cron-like scheduling.
- One-time and recurring tasks.
- Time-zone-aware schedules.
- Event-driven triggers.
- File and directory watchers.
- Git and CI event handling.
- Health-based alerts.
- Deadline reminders.
- Task-completion notifications.
- Proactive research digests.
- Daily and weekly summaries.
- Retry and missed-run policies.
- Duplicate-event protection.
- Quiet hours.
- Notification priorities.
- Approval requests.
- Delivery history.
- Per-channel permissions.
- Pause and resume controls.

## 29. Developer Platform and APIs

- Typed Rust internal APIs.
- Stable public API where appropriate.
- HTTP and WebSocket interfaces.
- Streaming task updates.
- Agent lifecycle APIs.
- Task and goal APIs.
- Memory read/write/search APIs.
- Graph query APIs.
- Tool registration APIs.
- Skill management APIs.
- Model/provider configuration APIs.
- Event subscription APIs.
- Health and diagnostic endpoints.
- API authentication and authorization.
- Versioned request/response schemas.
- OpenAPI documentation.
- SDKs where useful.
- Plugin development interfaces.
- Structured errors.
- Rate limits.
- Backward-compatibility tests.
- API contract testing.

## 30. Open-Source Governance and Maintainability

- Clear architecture documentation.
- Module ownership.
- Contribution guidelines.
- Issue and pull request templates.
- License compliance.
- Dependency auditing.
- Security disclosure process.
- Reproducible builds where practical.
- CI and automated tests.
- Formatting and linting.
- Release notes.
- Semantic versioning.
- Migration guides.
- Public roadmap.
- Architecture decision records.
- Feature flags.
- Deprecation policy.
- Performance benchmarks.
- Community contribution process.
- Clear distinction between stable and experimental features.

## 31. Advanced Features for a Highly Autonomous Phoenix

These are ambitious capabilities that can differentiate Phoenix from a conventional chat agent. Treat them as engineering goals, not guaranteed capabilities.

- **Persistent autonomous operation**
  - Continue long-running goals across sessions and restarts.
  - Resume tasks from durable checkpoints.
  - Track work without keeping every agent continuously active.
  - Reassess priorities when new events arrive.
- **Adaptive coordination**
  - Learn which agent combinations work best for particular tasks.
  - Dynamically increase or decrease swarm size.
  - Route work based on observed performance.
  - Stop parallel work when its additional value is low.
- **Experience-based learning**
  - Reuse successful execution trajectories.
  - Convert repeated solutions into tested skills.
  - Identify recurring failure patterns.
  - Improve planning using validated outcomes.
- **Causal troubleshooting**
  - Build a graph of symptoms, changes, failures, and possible causes.
  - Test competing root-cause hypotheses.
  - Distinguish correlation from demonstrated causation.
  - Link diagnoses to logs, tests, and source evidence.
- **Predictive maintenance**
  - Detect early signs of a failing process or workflow.
  - Identify repeated crashes and resource pressure.
  - Recommend preventive actions.
  - Execute approved repairs and verify recovery.
- **Multi-agent knowledge synthesis**
  - Combine independent research findings.
  - Preserve disagreements rather than hiding them.
  - Identify shared evidence and conflicting assumptions.
  - Produce traceable conclusions.
- **Self-maintaining knowledge**
  - Detect outdated memories and documentation.
  - Revalidate important facts when appropriate.
  - Track changes in external dependencies.
  - Preserve historical facts instead of silently rewriting history.
- **Goal-driven capability acquisition**
  - Discover missing skills, tools, or knowledge.
  - Generate a proposed implementation plan.
  - Build and test the capability in isolation.
  - Request approval before installing or enabling privileged components.
- **Adaptive autonomy**
  - Increase autonomy for well-tested, low-risk operations.
  - Require stronger verification for high-impact operations.
  - Escalate ambiguous or dangerous actions to the user.
  - Let the user set explicit autonomy and approval policies.
- **Transparent intelligence**
  - Explain decisions using evidence and recorded actions.
  - Show what was searched, tested, and verified.
  - Distinguish observed facts from inferred conclusions.
  - Explain why a task is blocked or incomplete.

## 32. Master Checklist for Phoenix

Use this condensed list as the top-level project index.

### Brain and cognition
- [ ] Perception and intent detection
- [ ] Reasoning and metacognition
- [ ] Planning and decision-making
- [ ] Context engineering
- [ ] Persistent execution state

### Memory and knowledge
- [ ] Working, short-term, and long-term memory
- [ ] Episodic, semantic, and procedural memory
- [ ] Prospective, reflective, and negative memory
- [ ] Memory consolidation and decay
- [ ] Hybrid retrieval and RAG
- [ ] Temporal and knowledge graphs
- [ ] Second brain and project knowledge

### Agents and swarms
- [ ] Specialized subagents
- [ ] Dynamic agent creation
- [ ] Agent profiles, skills, and private memory
- [ ] Leader-worker and peer-to-peer swarms
- [ ] Task scheduling and dependency graphs
- [ ] Agent messaging and shared state
- [ ] Consensus, critique, and independent verification

### Autonomy and proactive systems
- [ ] Goals and autopilot
- [ ] Bots and operating modes
- [ ] Event-driven triggers
- [ ] Scheduled and background execution
- [ ] Monitoring and proactive alerts
- [ ] Recovery and self-healing
- [ ] Permission-aware autonomous actions

### Tools and intelligence
- [ ] MCP and A2A
- [ ] Shell, Git, and browser automation
- [ ] Coding and debugging agents
- [ ] Research and evidence verification
- [ ] Multimodal processing
- [ ] Model registry and intelligent routing
- [ ] Skill discovery and creation

### Self-improvement
- [ ] Execution trace analysis
- [ ] Failure analysis and learning
- [ ] Reusable skill generation
- [ ] Benchmark-driven optimization
- [ ] Isolated experiments and staging
- [ ] Regression checks and rollback

### Infrastructure
- [ ] Rust-first backend
- [ ] Desktop application
- [ ] Database and storage abstraction
- [ ] Graph and vector retrieval
- [ ] Security and permissions
- [ ] Observability and evaluation
- [ ] Deployment, updates, and portability

### User experience
- [ ] Chat and project workspace
- [ ] Task board and workflow visualization
- [ ] Agent and swarm dashboard
- [ ] Memory and graph explorer
- [ ] Logs and diagnostic viewer
- [ ] Approvals and notifications
- [ ] API and extension platform

## 33. Recommended Implementation Order

1. **Core runtime:** Rust architecture, model adapters, tool registry, execution loop, configuration, durable state, logging, permissions, and tests.
2. **Brain and memory:** typed memories, retrieval, consolidation, context assembly, project knowledge, and knowledge graph.
3. **Agents and graph workflows:** subagents, typed handoffs, task graphs, workflow execution, swarm coordination, and independent verification.
4. **Autopilot and proactive behavior:** goals, scheduling, event triggers, background work, resource-aware routing, checkpoints, and safe recovery.
5. **Self-improvement:** trace-based learning, skill creation, benchmark suites, isolated experiments, regression testing, and controlled promotion.
6. **Complete desktop platform:** polished UI, project workspace, visual graph editor, observability, integrations, packaging, and cross-session recovery.

## 34. Further Reading

- [Memory in the Age of AI Agents — research paper](https://openreview.net/pdf/180d26775b5edf368b1aea4bcf724855acc29c14.pdf) — a taxonomy of factual, experiential, and working memory.
- [Awesome Agentic Memory](https://github.com/aviskaar/awesome-agentic-memory) — a curated collection of memory systems, graph approaches, benchmarks, and research.
- [Microsoft Multi-Agent Reference Architecture](https://microsoft.github.io/multi-agent-reference-architecture/docs/reference-architecture/Reference-Architecture.html) — agent orchestration, communication, routing, and tools.
- [Google Cloud GraphRAG Architecture](https://docs.cloud.google.com/architecture/agentic-ai/multimodal-graph-rag-resource-orchestration) — combining knowledge graphs, multimodal information, and retrieval.
- [Agent Swarm Memory Architecture](https://docs.agent-swarm.dev/docs/architecture/memory) — an example of agent-scoped and shared memory, retrieval ranking, expiry, and access controls.

## Final Design Principle

Phoenix should not be defined by the number of features it has. It should be defined by how reliably its brain, memory, agents, tools, workflows, and learning systems cooperate to complete real tasks. Prioritize durable state, evidence-backed memory, safe delegation, measurable verification, and recoverable execution before adding more complexity.
