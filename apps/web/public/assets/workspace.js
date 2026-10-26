import { ApiError, responseJson, observeRun, RunProjection } from "./browser-client.mjs";

const $ = (id) => document.getElementById(id);
const esc = (value) => String(value ?? "").replace(/[&<>"']/g, (character) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[character]);
const terminal = (state) => ["completed", "failed", "cancelled"].includes(state);
const textOf = (parts) => {
  if (typeof parts === "string") { try { parts = JSON.parse(parts); } catch { return parts; } }
  return Array.isArray(parts) ? parts.map((part) => part.text || "").join("\n") : "";
};
const storageGet = (key) => { try { return sessionStorage.getItem(key); } catch { return null; } };
const storageSet = (key, value) => { try { value == null ? sessionStorage.removeItem(key) : sessionStorage.setItem(key, value); } catch { /* cookie auth still works */ } };
let tokenPrompt = null;

async function authorizedFetch(path, options = {}) {
  const headers = new Headers(options.headers || {});
  const token = storageGet("phoenix_api_token");
  if (token) headers.set("Authorization", `Bearer ${token}`);
  let response = await fetch(path, { ...options, headers, credentials: "same-origin" });
  if (response.status === 401 && !options.signal?.aborted) {
    tokenPrompt ??= Promise.resolve().then(() => window.prompt("Phoenix API token (kept only for this browser session):"));
    const entered = await tokenPrompt;
    tokenPrompt = null;
    if (entered) {
      storageSet("phoenix_api_token", entered);
      headers.set("Authorization", `Bearer ${entered}`);
      response = await fetch(path, { ...options, headers, credentials: "same-origin" });
    }
  }
  return response;
}

async function api(path, options = {}) {
  const headers = new Headers(options.headers || {});
  if (options.body) headers.set("Content-Type", "application/json");
  headers.set("Accept", "application/json");
  return responseJson(await authorizedFetch(path, { ...options, headers }));
}

let activeThread = null;
let threads = [];
let models = [];
let selectedModel = storageGet("phoenix_selected_model") || "";
let projection = null;
let observation = null;
let generation = 0;
let submitting = false;
let inspectorGeneration = 0;
let inspectorTimer = null;
let renderFrame = null;

function showError(error) {
  const diagnostic = error?.diagnostic || (error?.remediation ? error : null);
  $("requestError").classList.remove("hidden");
  $("errorMessage").textContent = diagnostic?.message || error?.message || String(error);
  $("errorAdvice").textContent = diagnostic?.remediation || "The run is preserved. Reconnect to inspect it; do not resubmit a prompt to recover an interrupted connection.";
  $("errorRequestId").textContent = diagnostic?.request_id ? `Provider request: ${diagnostic.request_id}` : "";
}

function clearError() { $("requestError").classList.add("hidden"); }

function setBusy(state) {
  const busy = submitting || (projection && !terminal(projection.state) && projection.state !== "awaiting_approval");
  const parked = projection?.state === "awaiting_approval";
  $("messageInput").disabled = !activeThread || busy || parked;
  $("sendButton").disabled = !activeThread || busy || parked || !selectedModel;
  $("modelSelect").disabled = busy || parked;
  $("sendButton").textContent = parked ? "Review approval below" : busy ? "Running…" : "Send ↗";
  $("cancelButton").classList.toggle("hidden", !projection || terminal(projection.state));
  if (state) $("connectionState").textContent = state;
}

async function refreshModels() {
  try {
    const result = await api("/api/models");
    models = (result.data || []).sort((a, b) => String(a.display_name || a.id).localeCompare(String(b.display_name || b.id)));
    if (!models.some((model) => model.id === selectedModel && model.selectable)) {
      selectedModel = models.find((model) => model.id === result.default_model && model.selectable)?.id || models.find((model) => model.selectable)?.id || "";
    }
    $("modelSelect").replaceChildren();
    for (const model of models) {
      const option = document.createElement("option");
      option.value = model.id;
      option.textContent = `${model.display_name || model.id} · ${model.provider}${model.streaming ? "" : " (buffered reply)"}`;
      option.disabled = !model.selectable;
      $("modelSelect").append(option);
    }
    $("modelSelect").value = selectedModel;
    $("modelList").innerHTML = models.length ? models.map((model) => `<div class="model"><div><strong>${esc(model.display_name || model.id)}</strong><div class="tag">${esc(model.id)} · ${esc(model.provider)} · ${model.streaming ? "streaming" : "buffered"}${model.tools ? " · tools" : " · no tools"}</div></div><span class="tag">${model.selectable ? "Configured" : "Unavailable"}</span></div>`).join("") : '<div class="state">No model is configured. Add a provider and model in phoenix.toml.</div>';
    setBusy();
  } catch (error) { $("modelList").textContent = error.message; showError(error); }
}

function renderThreads() {
  $("threadCount").textContent = `${threads.length} saved`;
  $("threadList").innerHTML = threads.length ? threads.map((thread) => `<button class="thread ${thread.id === activeThread ? "active" : ""}" data-thread="${esc(thread.id)}"><div class="thread-title">${esc(thread.title || "Untitled conversation")}</div><div class="thread-meta">${esc(thread.workspace || "Local workspace")}</div></button>`).join("") : '<div class="empty">Create a conversation to begin.</div>';
}

async function refreshThreads() {
  const result = await api("/api/threads");
  threads = result.data || [];
  renderThreads();
}

async function loadTranscript(thread, currentGeneration = generation) {
  const result = await api(`/api/threads/${encodeURIComponent(thread)}/messages`);
  if (generation !== currentGeneration || activeThread !== thread) return;
  const messages = (result.data || []).filter((message) => !textOf(message.parts).includes("<turn_aborted>"));
  $("messages").replaceChildren();
  for (const message of messages) {
    const bubble = document.createElement("div");
    bubble.className = `bubble ${message.role === "user" ? "user" : "assistant"}`;
    bubble.dataset.messageId = message.id;
    const role = document.createElement("div"); role.className = "role"; role.textContent = message.role;
    const text = document.createElement("div"); text.className = "message-text"; text.textContent = textOf(message.parts);
    bubble.append(role, text);
    $("messages").append(bubble);
  }
  if (!messages.length) $("messages").innerHTML = '<div class="empty">No messages yet.</div>';
  $("messages").scrollTop = $("messages").scrollHeight;
}

function stopWatching() {
  observation?.abort(); observation = null;
  clearTimeout(inspectorTimer);
  if (renderFrame) cancelAnimationFrame(renderFrame);
  renderFrame = null;
}

async function openThread(id) {
  stopWatching();
  const currentGeneration = ++generation;
  activeThread = id; projection = null;
  storageSet("phoenix_active_thread", id);
  clearError();
  $("activeTitle").textContent = threads.find((thread) => thread.id === id)?.title || "Conversation";
  $("runId").textContent = "No run selected";
  $("runState").textContent = "No run selected";
  $("liveTools").replaceChildren();
  renderThreads(); setBusy();
  try {
    await loadTranscript(id, currentGeneration);
    const result = await api(`/api/threads/${encodeURIComponent(id)}/runs`);
    if (generation !== currentGeneration) return;
    const runs = result.data || [];
    $("runHistory").replaceChildren();
    for (const run of runs) {
      const option = document.createElement("option"); option.value = run.id;
      option.textContent = `${run.id} · ${run.state} · ${run.model || "model not recorded"}`;
      $("runHistory").append(option);
    }
    const latest = runs[0];
    if (latest) await selectRun(latest.id, !terminal(latest.state));
    else {
      $("runEvents").innerHTML = '<div class="state">Progress will appear when a run is accepted.</div>';
      $("runDiff").textContent = "No recorded file diff.";
      $("verificationView").textContent = "No verification requested.";
    }
  } catch (error) { if (generation === currentGeneration) showError(error); }
}

async function selectRun(id, watch = false) {
  stopWatching();
  projection = new RunProjection(id);
  $("runHistory").value = id;
  await loadInspector(id, true);
  if (watch && projection?.runId === id && !terminal(projection.state)) void watchRun(id);
}

function renderLive() {
  renderFrame = null;
  if (!projection) return;
  $("runId").textContent = projection.runId;
  $("runState").textContent = projection.state.replaceAll("_", " ");
  if (projection.text && !projection.replyCompleted) {
    let live = document.getElementById("liveReply");
    if (!live) {
      live = document.createElement("div"); live.id = "liveReply"; live.className = "bubble assistant";
      const role = document.createElement("div"); role.className = "role"; role.textContent = "assistant · live";
      const text = document.createElement("div"); text.className = "message-text";
      live.append(role, text); $("messages").append(live);
    }
    live.querySelector(".message-text").textContent = projection.text;
    $("messages").scrollTop = $("messages").scrollHeight;
  }
  $("liveTools").innerHTML = [...projection.tools.values()].map((tool) => `<details class="tool-result"><summary>${esc(tool.tool)} · ${esc(tool.state)}</summary>${tool.arguments ? `<pre>${esc(JSON.stringify(tool.arguments, null, 2))}</pre>` : ""}${tool.output ? `<pre>${esc(tool.output)}</pre>` : ""}</details>`).join("");
  $("runEvents").innerHTML = projection.progress.map((event) => `<div class="model"><div><strong>${esc(event.message)}</strong><div class="tag">#${event.seq} · ${esc(event.kind)}</div></div><span class="tag">${esc(event.severity)}</span></div>`).join("") || '<div class="state">Run accepted; waiting for its first progress event.</div>';
  renderDiff(projection.diff);
  if (projection.diagnostic && projection.diagnostic.code !== "approval_required") showError(projection.diagnostic);
  setBusy();
}

function scheduleRender() { renderFrame ??= requestAnimationFrame(renderLive); }

function renderDiff(diff) {
  const view = $("runDiff"); view.replaceChildren();
  if (diff == null) { view.textContent = "No file diff was recorded for this run."; return; }
  if (!diff) { view.textContent = "Diff tracking was invalidated by an inexact/partial patch. Inspect files before applying or retrying changes."; return; }
  for (const line of diff.split("\n")) {
    const span = document.createElement("span");
    span.className = line.startsWith("+") && !line.startsWith("+++") ? "diff-added" : line.startsWith("-") && !line.startsWith("---") ? "diff-removed" : line.startsWith("@@") ? "diff-hunk" : "";
    span.textContent = `${line}\n`; view.append(span);
  }
}

function renderVerification(verification) {
  const view = $("verificationView");
  const labels = { evidence_verified: "Verified by recorded evidence", operator_accepted: "Accepted by an operator — not an automated test pass", operator_rejected: "Rejected by an operator", awaiting_review: "Awaiting verification / operator review", unverified: "Unverified", not_requested: "No task verification requested" };
  view.innerHTML = `<strong class="${verification.verified ? "verified" : "muted"}">${esc(labels[verification.status] || verification.status)}</strong>${verification.message ? `<p>${esc(verification.message)}</p>` : ""}${verification.acceptance ? `<p>Acceptance: ${esc(verification.acceptance)}</p>` : ""}${verification.result ? `<details><summary>Task result</summary><pre>${esc(verification.result)}</pre></details>` : ""}${verification.report ? `<details open><summary>Recorded evidence / review</summary><pre>${esc(JSON.stringify(verification.report, null, 2))}</pre></details>` : ""}`;
}

async function loadInspector(id, rebuild = false) {
  const requestGeneration = ++inspectorGeneration;
  try {
    const data = await api(`/api/runs/${encodeURIComponent(id)}/inspector`);
    if (requestGeneration !== inspectorGeneration || projection?.runId !== id) return;
    if (rebuild) {
      projection = new RunProjection(id);
      for (const event of data.events || []) projection.apply(event);
    }
    projection.state = data.run.state;
    if (data.run.state === "completed") projection.replyCompleted = true;
    projection.model = data.run.model;
    if (!terminal(projection.state) && selectedModel !== projection.model && models.some((model) => model.id === projection.model)) {
      selectedModel = projection.model; $("modelSelect").value = selectedModel;
    }
    if (data.diff) projection.diff = data.diff.unified_diff ?? null;
    if (data.diagnostic && data.run.state === "failed") projection.diagnostic = data.diagnostic;
    $("runUsage").textContent = `${data.run.model || "model not recorded"} · ${data.run.tokens_in} input / ${data.run.tokens_out} output tokens · $${(data.run.cost_micros / 1e6).toFixed(4)} recorded · ${data.run.steps} model steps`;
    renderVerification(data.verification);
    renderLive();
    await refreshApprovals(id);
  } catch (error) { if (projection?.runId === id) showError(error); }
}

async function watchRun(id) {
  observation?.abort();
  const controller = new AbortController(); observation = controller;
  const currentGeneration = generation;
  clearError();
  try {
    const result = await observeRun({
      runId: id, cursor: projection?.cursor || 0, fetchImpl: authorizedFetch, signal: controller.signal,
      onEvent: (event) => {
        if (generation !== currentGeneration || projection?.runId !== id) return;
      projection.apply(event); scheduleRender();
        if (event.kind === "approval.requested") void refreshApprovals(id);
        if (["run.state_changed", "chat.closed"].includes(event.kind)) {
          clearTimeout(inspectorTimer); inspectorTimer = setTimeout(() => void loadInspector(id), 150);
        }
      },
      onState: (run) => { if (projection?.runId === id) projection.state = run.state; },
      onConnection: (status) => { if (generation === currentGeneration) $("connectionState").textContent = { connecting: "Connecting…", connected: "Live connection", reconnecting: "Reconnecting to the same run…", finished: "Journal caught up", disconnected: "Disconnected — use Reconnect" }[status]; },
    });
    if (generation !== currentGeneration || projection?.runId !== id) return;
    projection.state = result.state.state;
    await loadTranscript(activeThread, currentGeneration);
    await loadInspector(id);
    if (projection.state === "awaiting_approval") $("approvalPanel").scrollIntoView({ behavior: "smooth", block: "nearest" });
  } catch (error) {
    if (error.name !== "AbortError" && generation === currentGeneration) showError(error);
  } finally {
    if (observation === controller) observation = null;
    if (generation === currentGeneration) setBusy();
  }
}

async function send(event) {
  event.preventDefault();
  const content = $("messageInput").value.trim();
  if (!content || !activeThread || submitting || !selectedModel) return;
  stopWatching(); clearError();
  const thread = activeThread;
  const runId = `run_${crypto.randomUUID()}`;
  projection = new RunProjection(runId);
  projection.model = selectedModel;
  const request = { run_id: runId, content, model: selectedModel };
  submitting = true; setBusy("Accepting run…"); renderLive();
  try {
    let accepted;
    try { accepted = await api(`/api/threads/${encodeURIComponent(thread)}/runs`, { method: "POST", body: JSON.stringify(request) }); }
    catch (error) {
      if (error instanceof ApiError) throw error;
      // A lost acceptance response may still have started work. Inspect the exact ID first.
      accepted = await api(`/api/runs/${encodeURIComponent(runId)}/inspector`).then(() => ({ run_id: runId }));
    }
    if (activeThread !== thread) return;
    $("messageInput").value = "";
    const option = document.createElement("option"); option.value = runId; option.textContent = `${runId} · running · ${selectedModel}`;
    $("runHistory").prepend(option); $("runHistory").value = runId;
    await loadTranscript(thread);
    submitting = false;
    void watchRun(accepted.run_id);
  } catch (error) {
    if (projection?.runId === runId) { projection = null; $("runState").textContent = "Not accepted"; }
    showError(error);
  } finally { submitting = false; setBusy(); }
}

async function refreshApprovals(runId = projection?.runId) {
  const suffix = runId ? `?run_id=${encodeURIComponent(runId)}` : "";
  try {
    const result = await api(`/api/approvals${suffix}`);
    if (runId && projection?.runId !== runId) return;
    const rows = result.data || [];
    $("approvalCount").textContent = `${rows.length} awaiting action`;
    $("approvalList").replaceChildren();
    if (!rows.length) { $("approvalList").innerHTML = '<div class="state">No tool calls are awaiting your decision.</div>'; return; }
    for (const row of rows) {
      const card = document.createElement("div"); card.className = "swarm-task";
      card.innerHTML = `<strong>${esc(row.tool)} · ${esc(row.risk)}</strong><div class="tag">${esc(row.state)} · call ${esc(row.call_id)} · expires ${esc(row.expires_at)}</div><p>${esc(row.reason)}</p><details><summary>Exact call (secrets redacted)</summary><pre class="approval-arguments">Loading call…</pre></details><div class="tag approval-consequence"></div><div class="swarm-actions">${row.state === "pending" ? '<select class="approval-scope" aria-label="Approval scope"><option value="once">This call only</option><option value="session">Matching calls this session</option></select><input class="approval-note" maxlength="1024" placeholder="Decision note" aria-label="Decision note"><button class="primary" data-choice="allow">Approve & resume</button><button class="danger" data-choice="deny">Deny & continue</button>' : '<button class="primary" data-choice="resume">Resume decided call</button>'}</div>`;
      $("approvalList").append(card);
      api(`/api/approvals/${encodeURIComponent(row.id)}`).then((detail) => {
        card.querySelector(".approval-arguments").textContent = detail.arguments ? JSON.stringify(detail.arguments, null, 2) : "Arguments were erased after the decision.";
        card.querySelector(".approval-consequence").textContent = detail.consequence?.summary || "Effects must be reviewed before approval.";
      }).catch((error) => { card.querySelector(".approval-arguments").textContent = error.message; });
      card.querySelectorAll("[data-choice]").forEach((button) => button.onclick = () => void decideAndResume(row, card, button.dataset.choice));
    }
  } catch (error) { $("approvalList").textContent = error.message; }
}

async function decideAndResume(row, card, choice) {
  if (choice !== "resume" && !window.confirm(`${choice === "allow" ? "Approve" : "Deny"} the exact ${row.tool} call? The decision is recorded and current policy is checked again.`)) return;
  card.querySelectorAll("button").forEach((button) => { button.disabled = true; });
  try {
    if (choice !== "resume") await api(`/api/approvals/${encodeURIComponent(row.id)}/decision`, {
      method: "POST", body: JSON.stringify({ allow: choice === "allow", scope: choice === "allow" ? card.querySelector(".approval-scope").value : "once", note: card.querySelector(".approval-note").value || null }),
    });
    const resumed = await api(`/api/approvals/${encodeURIComponent(row.id)}/resume/async`, { method: "POST", body: "{}" });
    if (activeThread !== row.thread_id) await openThread(row.thread_id);
    else await selectRun(resumed.run_id, true);
  } catch (error) { showError(error); await refreshApprovals(row.run_id); }
}

async function refreshReviews() {
  try {
    const [review, running] = await Promise.all([api("/api/tasks?state=verifying&limit=50"), api("/api/tasks?state=running&limit=50")]);
    const tasks = [...(review.data || []), ...(running.data || [])];
    $("reviewCount").textContent = `${(review.data || []).length} awaiting review`;
    $("reviewList").innerHTML = tasks.length ? tasks.map((task) => `<div class="swarm-task" data-task="${esc(task.id)}" data-goal="${esc(task.goal_id)}"><strong>${esc(task.title)} · ${esc(task.state)}</strong><div class="tag">${esc(task.role || "general")} · attempt ${task.attempts}/${task.max_attempts}</div><details><summary>Result</summary><pre>${esc(task.result || "No result yet")}</pre></details><div class="swarm-actions"><button class="secondary" data-task-action="inspect">Evidence & diff</button>${task.state === "verifying" ? '<input class="review-reason" maxlength="4096" placeholder="Review reason (required to reject)" aria-label="Review reason"><button class="primary" data-task-action="accept">Accept</button><button class="danger" data-task-action="reject">Reject</button>' : '<button class="danger" data-task-action="cancel">Stop task</button>'}</div></div>`).join("") : '<div class="state">No tasks need review.</div>';
  } catch (error) { $("reviewList").textContent = error.message; }
}

async function taskAction(row, action) {
  const base = `/api/goals/${encodeURIComponent(row.dataset.goal)}/tasks/${encodeURIComponent(row.dataset.task)}`;
  try {
    if (action === "inspect") {
      const result = await api(`${base}/inspection`);
      renderVerification(result);
      if (result.run_ids?.length) await selectRun(result.run_ids[0]);
      $("verificationPanel").scrollIntoView({ behavior: "smooth", block: "nearest" });
      return;
    }
    if (action === "cancel") {
      if (!window.confirm("Stop this running task without retrying it?")) return;
      await api(`${base}/cancel`, { method: "POST" });
    } else {
      const reason = row.querySelector(".review-reason").value.trim();
      if (action === "reject" && !reason) throw new Error("A reason is required to reject a task.");
      if (!window.confirm(`${action === "accept" ? "Accept" : "Reject"} this task? This records an operator verdict, not an automated test result.`)) return;
      await api(`${base}/resolve`, { method: "POST", body: JSON.stringify({ decision: action, reason: reason || null }) });
    }
    await refreshReviews();
    if (projection) await loadInspector(projection.runId);
  } catch (error) { showError(error); }
}

$("composer").onsubmit = send;
$("modelSelect").onchange = () => { selectedModel = $("modelSelect").value; storageSet("phoenix_selected_model", selectedModel); };
$("threadList").onclick = (event) => { const button = event.target.closest("[data-thread]"); if (button) void openThread(button.dataset.thread); };
$("newThread").onclick = async () => {
  try { const thread = await api("/api/threads", { method: "POST", body: JSON.stringify({ title: "New conversation" }) }); await refreshThreads(); await openThread(thread.id); $("messageInput").focus(); }
  catch (error) { showError(error); }
};
$("runHistory").onchange = () => void selectRun($("runHistory").value, true);
$("reconnectButton").onclick = () => { if (projection) void watchRun(projection.runId); };
$("inspectorRefresh").onclick = () => { if (projection) void loadInspector(projection.runId, true); };
async function refreshRecoveryRuns() {
  try {
    const result = await api("/api/runs/recovery");
    const rows = result.data || [];
    $("recoveryRuns").innerHTML = rows.map((run) => '<div class="model"><div><strong>' + esc(run.state) + ' · ' + esc(run.id) + '</strong><div class="tag">' + esc(run.latest_event?.kind || "no journal event") + ' · ' + esc(run.latest_event?.message || run.error || "No interruption detail") + '</div></div><button class="secondary" data-resume-run="' + esc(run.id) + '">Resume</button></div>').join("") || '<div class="state">No active runs need recovery.</div>';
  } catch (error) { $("recoveryRuns").textContent = error.message; }
}
$("recoveryRefresh").onclick = () => void refreshRecoveryRuns();
$("recoveryRuns").addEventListener("click", async (event) => {
  const button = event.target.closest("[data-resume-run]"); if (!button) return;
  button.disabled = true;
  try {
    await api("/api/runs/" + encodeURIComponent(button.dataset.resumeRun) + "/resume", { method: "POST" });
    await refreshRecoveryRuns();
  } catch (error) { button.disabled = false; $("recoveryRuns").insertAdjacentHTML("afterbegin", '<div class="state">' + esc(error.message) + '</div>'); }
});
$("approvalRefresh").onclick = () => void refreshApprovals();
$("cancelButton").onclick = async () => {
  if (!projection || !window.confirm(`Stop run ${projection.runId}? Already committed changes are not rolled back.`)) return;
  $("cancelButton").disabled = true;
  try { await api(`/api/runs/${encodeURIComponent(projection.runId)}/cancel`, { method: "POST" }); $("connectionState").textContent = "Cancellation requested"; if (!observation) void watchRun(projection.runId); }
  catch (error) { showError(error); }
  finally { $("cancelButton").disabled = false; }
};
$("reviewList").onclick = (event) => { const button = event.target.closest("[data-task-action]"); if (button) void taskAction(button.closest("[data-task]"), button.dataset.taskAction); };
$("copyDiff").onclick = async () => {
  if (!projection?.diff) return;
  try { await navigator.clipboard.writeText(projection.diff); $("copyDiff").textContent = "Copied"; }
  catch (error) { showError(error); }
};
$("downloadDiff").onclick = () => {
  if (!projection?.diff) return;
  const url = URL.createObjectURL(new Blob([projection.diff], { type: "text/x-diff" }));
  const link = document.createElement("a"); link.href = url; link.download = `${projection.runId}.patch`; link.click(); URL.revokeObjectURL(url);
};

// Keep the existing memory, planning, workforce and automation surfaces while moving chat
// transport to a tested module. None of these helpers invent execution/verification results.
let plannedGoalId = null;
let activeAssessmentId = null;
let wfBotCache = new Map();
let wfRolesReady = false;

async function refreshHealth() {
  try { const health = await api("/api/health"); $("healthText").textContent = `Service ready · ${health.version}`; $("dbStatus").textContent = "Connected"; }
  catch (error) { $("healthDot").style.background = "var(--red)"; $("healthText").textContent = "Service unavailable"; $("dbStatus").textContent = error.message; }
}

async function refreshTools() {
  try { const result = await api("/api/tools"); $("toolList").innerHTML = (result.data || []).map((tool) => `<div class="model"><div><strong>${esc(tool.name)}</strong><div class="tag">${esc(tool.description)}</div></div><span class="tag">${esc(tool.risk)}</span></div>`).join("") || '<div class="state">No tools enabled.</div>'; }
  catch (error) { $("toolList").textContent = error.message; }
}

async function refreshMemory(query = "") {
  try {
    const result = await api(`/api/memory?limit=30${query ? `&q=${encodeURIComponent(query)}` : ""}`);
    $("memoryList").innerHTML = (result.data || []).map((hit) => { const item = hit.item || hit; return `<div class="memory-row"><div class="memory-copy"><strong>${esc(item.summary || item.kind)}</strong><p>${esc(item.content)}</p><div class="tag">${esc((item.tags || []).join(" · "))}</div></div><button class="danger" data-memory-id="${esc(item.id)}">Delete</button></div>`; }).join("") || '<div class="state">No matching memories.</div>';
  } catch (error) { $("memoryList").textContent = error.message; }
}

$("memorySearch").onclick = () => void refreshMemory($("memoryQuery").value.trim());
$("memoryRefresh").onclick = () => void refreshMemory();
$("memoryList").onclick = async (event) => {
  const button = event.target.closest("[data-memory-id]"); if (!button || !window.confirm("Delete this memory?")) return;
  try { await api(`/api/memory/${encodeURIComponent(button.dataset.memoryId)}`, { method: "DELETE" }); await refreshMemory($("memoryQuery").value.trim()); } catch (error) { showError(error); }
};
$("memoryForm").onsubmit = async (event) => {
  event.preventDefault();
  try { await api("/api/memory", { method: "POST", body: JSON.stringify({ kind: $("memoryKind").value, content: $("memoryContent").value.trim(), summary: $("memorySummary").value.trim() || null, tags: $("memoryTags").value.split(",").map((tag) => tag.trim()).filter(Boolean).slice(0, 32), confidence: .7, salience: .7 }) }); $("memoryForm").reset(); await refreshMemory(); } catch (error) { showError(error); }
};

async function savePlan(generate = false) {
  $("swarmStatus").textContent = "Validating plan…"; plannedGoalId = null;
  try {
    const tasks = generate ? null : JSON.parse($("swarmTasks").value);
    const goal = await api("/api/goals", { method: "POST", body: JSON.stringify({ title: $("swarmGoal").value.trim(), description: $("swarmSummary").value.trim() || null }) });
    plannedGoalId = goal.id;
    const result = await api(`/api/goals/${encodeURIComponent(goal.id)}/plan${generate ? "/generate" : ""}`, { method: "POST", ...(generate ? {} : { body: JSON.stringify({ summary: $("swarmSummary").value.trim(), tasks }) }) });
    $("swarmStatus").textContent = `Saved ${result.tasks.length} tasks. Review before activating.`;
    $("swarmResult").innerHTML = result.tasks.map((task) => `<div class="swarm-task"><strong>${esc(task.title)}</strong><div class="tag">${esc(task.role)} · ${esc(task.state)}</div><p>${esc(task.acceptance || "No acceptance criteria")}</p></div>`).join("");
    $("swarmActivate").classList.remove("hidden");
    $("assessmentCreate").disabled = false;
  } catch (error) { $("swarmStatus").textContent = `${error.message}${plannedGoalId ? `; draft goal ${plannedGoalId} remains unactivated.` : ""}`; }
}
$("swarmForm").onsubmit = (event) => { event.preventDefault(); void savePlan(); };
$("assessmentCreate").onclick = async () => {
  if (!plannedGoalId) return;
  const name = $("assessmentName").value.trim(), metric = $("assessmentMetric").value.trim();
  const baseline = Number($("assessmentBaseline").value), target = Number($("assessmentTarget").value);
  if (!name || !metric || !Number.isFinite(baseline) || !Number.isFinite(target)) {
    $("swarmStatus").textContent = "Enter an assessment name, metric, baseline, and target."; return;
  }
  try {
    const response = await api("/api/goals/" + encodeURIComponent(plannedGoalId) + "/assessments", { method: "POST", body: JSON.stringify({ name, metric, direction: $("assessmentDirection").value, baseline, target }) });
    activeAssessmentId = response.data.id;
    $("swarmResult").insertAdjacentHTML("beforeend", '<div class="swarm-task" data-assessment="' + esc(activeAssessmentId) + '"><strong>' + esc(name) + ' · ' + esc(metric) + '</strong><div class="tag">Baseline ' + esc(baseline) + ' · target ' + esc(target) + ' · active</div><input data-assessment-value type="number" step="any" placeholder="Measured value" aria-label="Measured value"><textarea data-assessment-evidence maxlength="16000" placeholder=\'Evidence JSON, for example {"source":"..."}\' aria-label="Assessment evidence">{"source":""}</textarea><button class="secondary" data-assessment-record type="button">Record evidence and measurement</button><div data-assessment-history></div></div>');
    $("swarmStatus").textContent = "Assessment created. Record each measured iteration with evidence.";
  } catch (error) { $("swarmStatus").textContent = error.message; }
};
$("swarmResult").addEventListener("click", async (event) => {
  const button = event.target.closest("[data-assessment-record]"); if (!button) return;
  const card = button.closest("[data-assessment]");
  try {
    const evidence = JSON.parse(card.querySelector("[data-assessment-evidence]").value);
    const value = Number(card.querySelector("[data-assessment-value]").value);
    if (!Number.isFinite(value)) throw new Error("Enter a finite measured value.");
    const result = await api("/api/goals/" + encodeURIComponent(plannedGoalId) + "/assessments/" + encodeURIComponent(card.dataset.assessment) + "/iterations", { method: "POST", body: JSON.stringify({ value, evidence }) });
    const row = result.data;
    card.querySelector("[data-assessment-history]").insertAdjacentHTML("afterbegin", '<div class="tag">Iteration ' + esc(row.sequence) + ' · value ' + esc(row.value) + ' · best ' + esc(row.best_value) + ' · ' + esc(row.state) + (row.stop_reason ? ' (' + esc(row.stop_reason) + ')' : '') + '</div>');
    if (row.state !== "active") button.disabled = true;
  } catch (error) { $("swarmStatus").textContent = error.message; }
});
$("swarmGenerate").onclick = () => void savePlan(true);
$("swarmActivate").onclick = async () => {
  if (!plannedGoalId || !window.confirm("Activate this reviewed goal? Workers may start its tasks.")) return;
  try { await api(`/api/goals/${encodeURIComponent(plannedGoalId)}`, { method: "PATCH", body: JSON.stringify({ state: "active" }) }); $("swarmStatus").textContent = "Goal activated. Results still require verification."; $("swarmActivate").classList.add("hidden"); await refreshReviews(); await refreshWorkforce(); } catch (error) { showError(error); }
};

async function refreshWorkforce() {
  try {
    const [botsResult, kill, goalsResult, swarmsResult, roles] = await Promise.all([api("/api/bots?limit=200"), api("/api/bots/kill-switch"), api("/api/goals?limit=200"), api("/api/swarms?limit=200"), api("/api/agents")]);
    const bots = botsResult.data || []; wfBotCache = new Map(bots.map((bot) => [bot.id, bot]));
    $("wfKill").textContent = kill.data?.active ? "FLEET FROZEN" : "FLEET DISPATCH ACTIVE";
    $("wfFreeze").classList.toggle("hidden", !!kill.data?.active); $("wfUnfreeze").classList.toggle("hidden", !kill.data?.active);
    if (!wfRolesReady) { $("wfBotRole").innerHTML = (roles.data || []).map((role) => `<option value="${esc(role.id)}">${esc(role.id)}</option>`).join(""); wfRolesReady = true; }
    $("wfSwarmGoal").innerHTML = (goalsResult.data || []).filter((goal) => goal.state === "active").map((goal) => `<option value="${esc(goal.id)}">${esc(goal.title)}</option>`).join("");
    $("wfSwarmMembers").innerHTML = bots.filter((bot) => bot.dispatchable).map((bot) => `<option value="${esc(bot.id)}">${esc(bot.name)} (${esc(bot.role)})</option>`).join("");
    $("wfBots").innerHTML = bots.map((bot) => `<div class="model"><div><strong>${esc(bot.name)}</strong><div class="tag">${esc(bot.role)} · ${esc(bot.state)}${bot.paused ? " · paused" : ""}</div></div><div class="swarm-actions"><button class="secondary" data-bot="${esc(bot.id)}" data-bot-action="pause">${bot.paused ? "Resume" : "Pause"}</button><button class="secondary" data-bot="${esc(bot.id)}" data-bot-action="sleep">${bot.state === "sleeping" ? "Wake" : "Sleep"}</button><button class="secondary" data-bot="${esc(bot.id)}" data-bot-action="suspend">${bot.state === "suspended" ? "Activate" : "Suspend"}</button><button class="secondary" data-bot="${esc(bot.id)}" data-bot-action="inbox">Inbox</button><button class="danger" data-bot="${esc(bot.id)}" data-bot-action="archive">Archive</button></div></div>`).join("") || '<div class="state">No bots yet.</div>';
    $("wfSwarms").innerHTML = (swarmsResult.data || []).map((swarm) => `<div class="model" data-swarm-card="${esc(swarm.id)}"><div><strong>${esc(swarm.name || swarm.id)}</strong><div class="tag">${esc(swarm.state)} · concurrency ${swarm.max_concurrency}</div></div><div class="swarm-actions"><button class="secondary" data-swarm="${esc(swarm.id)}" data-swarm-action="tasks">Tasks & handoff</button><button class="secondary" data-swarm="${esc(swarm.id)}" data-swarm-action="plan">Plan & revisions</button>${(swarm.state === "planning" ? ["start", "cancel"] : swarm.state === "running" ? ["pause", "cancel"] : swarm.state === "paused" ? ["resume", "cancel"] : []).map((action) => `<button class="secondary" data-swarm="${esc(swarm.id)}" data-swarm-action="${action}">${action}</button>`).join("")}</div><div class="swarm-result" data-swarm-task-panel hidden></div><div class="swarm-result" data-swarm-plan-panel hidden></div></div>`).join("") || '<div class="state">No swarms yet.</div>';
    $("wfStatus").textContent = "Workforce loaded.";
  } catch (error) { $("wfStatus").textContent = error.message; }
}
$("wfBotForm").onsubmit = async (event) => {
  event.preventDefault();
  try { await api("/api/bots", { method: "POST", body: JSON.stringify({ name: $("wfBotName").value.trim(), role: $("wfBotRole").value || "general", model: $("wfBotModel").value.trim() || null, department: $("wfBotDepartment").value.trim() || null }) }); $("wfBotForm").reset(); await refreshWorkforce(); } catch (error) { $("wfStatus").textContent = error.message; }
};
$("wfBots").onclick = async (event) => {
  const button = event.target.closest("[data-bot-action]"); if (!button) return;
  const bot = wfBotCache.get(button.dataset.bot); if (!bot) return;
  const base = `/api/bots/${encodeURIComponent(bot.id)}`;
  try {
    if (button.dataset.botAction === "inbox") {
      const result = await api(`${base}/inbox?unread_only=false&limit=20`);
      $("wfInbox").innerHTML = (result.data || []).map((message) => `<div class="model"><div><strong>${esc(message.from_bot)} · ${esc(message.status)}</strong><p>${esc(message.content)}</p></div>${message.status === "acked" ? "" : `<button class="secondary" data-ack="${esc(message.id)}" data-recipient="${esc(bot.id)}">Ack</button>`}</div>`).join("") || '<div class="state">Inbox empty.</div>';
      return;
    }
    if (button.dataset.botAction === "pause") {
      const reason = bot.paused ? null : window.prompt("Reason for pausing this bot:"); if (!bot.paused && !reason) return;
      await api(`${base}/${bot.paused ? "resume" : "pause"}`, { method: "POST", body: JSON.stringify(reason ? { reason } : {}) });
    } else {
      const action = button.dataset.botAction;
      if (action === "archive" && !window.confirm("Archive this bot?")) return;
      const next = action === "archive" ? "archived" : action === "sleep" ? bot.state === "sleeping" ? "active" : "sleeping" : bot.state === "suspended" ? "active" : "suspended";
      await api(`${base}/state`, { method: "POST", body: JSON.stringify({ state: next, reason: "operator changed state from the workforce panel" }) });
    }
    await refreshWorkforce();
  } catch (error) { $("wfStatus").textContent = error.message; }
};
$("wfInbox").onclick = async (event) => {
  const button = event.target.closest("[data-ack]"); if (!button) return;
  try { await api(`/api/bots/${encodeURIComponent(button.dataset.recipient)}/inbox/${encodeURIComponent(button.dataset.ack)}/ack`, { method: "POST", body: "{}" }); button.closest(".model").remove(); } catch (error) { $("wfStatus").textContent = error.message; }
};
$("wfFreeze").onclick = async () => { const reason = window.prompt("Reason for fleet-wide freeze:"); if (!reason) return; try { await api("/api/bots/kill-switch", { method: "POST", body: JSON.stringify({ active: true, reason }) }); await refreshWorkforce(); } catch (error) { showError(error); } };
$("wfUnfreeze").onclick = async () => { try { await api("/api/bots/kill-switch", { method: "POST", body: JSON.stringify({ active: false }) }); await refreshWorkforce(); } catch (error) { showError(error); } };
$("wfSwarmForm").onsubmit = async (event) => {
  event.preventDefault();
  try { await api("/api/swarms", { method: "POST", body: JSON.stringify({ goal_id: $("wfSwarmGoal").value, members: Array.from($("wfSwarmMembers").selectedOptions).map((option) => ({ bot_id: option.value })), name: $("wfSwarmName").value.trim() || null, max_concurrency: Number($("wfSwarmConcurrency").value) || 1 }) }); await refreshWorkforce(); } catch (error) { $("wfStatus").textContent = error.message; }
};
$("wfSwarms").onclick = async (event) => {
  const handoff = event.target.closest("[data-task-handoff], [data-task-salvage]");
  if (handoff) {
    const card = handoff.closest("[data-swarm-card]");
    const row = handoff.closest("[data-swarm-task]");
    const botId = row?.querySelector("[data-handoff-bot]")?.value;
    const reason = row?.querySelector("[data-handoff-reason]")?.value.trim();
    if (!botId || !reason) { $("wfStatus").textContent = "Choose a target bot and enter a handoff reason."; return; }
    const salvage = handoff.hasAttribute("data-task-salvage");
    const confirmation = salvage ? "Salvage this exhausted task and grant one additional attempt? Previous task/run events remain in history." : "Reassign this task to the selected bot? The handoff will be recorded in task and swarm history.";
    if (!window.confirm(confirmation)) return;
    handoff.disabled = true;
    try {
      const action = salvage ? "salvage" : "reassign";
      await api(`/api/swarms/${encodeURIComponent(card.dataset.swarmCard)}/tasks/${encodeURIComponent(row.dataset.swarmTask)}/${action}`, { method: "POST", body: JSON.stringify({ bot_id: botId, reason }) });
      $("wfStatus").textContent = salvage ? "Task salvaged and one attempt added." : "Task handoff recorded.";
      await refreshWorkforce();
      await showSwarmTasks(card.dataset.swarmCard);
    } catch (error) { $("wfStatus").textContent = error.message; handoff.disabled = false; }
    return;
  }
  const button = event.target.closest("[data-swarm-action]"); if (!button) return;
  const action = button.dataset.swarmAction;
  if (action === "tasks") { await showSwarmTasks(button.dataset.swarm); return; }
  if (action === "plan") { await showSwarmPlan(button.dataset.swarm); return; }
  if (!window.confirm(`${action} this swarm?`)) return;
  const reason = ["pause", "cancel"].includes(action) ? window.prompt("Reason:") : null;
  if (action === "pause" && !reason) return;
  try { await api(`/api/swarms/${encodeURIComponent(button.dataset.swarm)}/${action}`, { method: "POST", body: JSON.stringify(reason ? { reason } : {}) }); await refreshWorkforce(); } catch (error) { $("wfStatus").textContent = error.message; }
};

async function showSwarmTasks(swarmId) {
  const card = [...document.querySelectorAll("[data-swarm-card]")].find((item) => item.dataset.swarmCard === swarmId);
  const panel = card?.querySelector("[data-swarm-task-panel]");
  if (!panel) return;
  if (!panel.hidden) { panel.hidden = true; panel.replaceChildren(); return; }
  panel.hidden = false;
  panel.textContent = "Loading tasks…";
  try {
    const result = await api(`/api/swarms/${encodeURIComponent(swarmId)}/tasks?limit=100`);
    const tasks = result.data || [];
    if (!tasks.length) { panel.textContent = "This swarm has no assigned tasks."; return; }
    const bots = [...wfBotCache.values()].filter((bot) => bot.dispatchable && !bot.paused);
    panel.innerHTML = tasks.map((task) => {
      const handoffable = ["pending", "ready", "waiting_dependency", "retrying", "failed"].includes(task.state);
      const exhausted = task.state === "failed" && Number(task.attempts) >= Number(task.max_attempts);
      const targets = bots.filter((bot) => bot.id !== task.assigned_bot);
      return `<div class="swarm-task" data-swarm-task="${esc(task.id)}"><strong>${esc(task.title)} · ${esc(task.state)}</strong><div class="tag">${esc(task.role || "general")} · attempt ${task.attempts}/${task.max_attempts} · assigned ${esc(wfBotCache.get(task.assigned_bot)?.name || task.assigned_bot || "unassigned")}</div>${handoffable && targets.length ? `<div class="swarm-actions"><select data-handoff-bot aria-label="Target bot">${targets.map((bot) => `<option value="${esc(bot.id)}">${esc(bot.name)} · ${esc(bot.role)}</option>`).join("")}</select><input data-handoff-reason maxlength="2048" placeholder="Reason for handoff or salvage" aria-label="Reason for handoff or salvage">${exhausted ? '<button class="danger" data-task-salvage>Salvage +1 attempt</button>' : '<button class="secondary" data-task-handoff>Reassign</button>'}</div>` : handoffable ? '<p class="tag">No other dispatchable member bot is available.</p>' : ""}<details><summary>Checkpoint and task result</summary><pre>${esc(task.result || task.last_checkpoint?.summary || task.error || "No result or checkpoint recorded")}</pre></details></div>`;
    }).join("");
  } catch (error) { panel.textContent = `Tasks could not be loaded: ${error.message}`; }
}

async function showSwarmPlan(swarmId) {
  const card = [...document.querySelectorAll("[data-swarm-card]")].find((item) => item.dataset.swarmCard === swarmId);
  const panel = card && card.querySelector("[data-swarm-plan-panel]");
  if (!panel) return;
  if (!panel.hidden) { panel.hidden = true; panel.replaceChildren(); return; }
  panel.hidden = false;
  panel.textContent = "Loading plan revisions…";
  try {
    const result = await api("/api/swarms/" + encodeURIComponent(swarmId) + "/plan");
    panel.replaceChildren();
    const heading = document.createElement("h4");
    heading.textContent = result.current ? "Approved plan · version " + result.current.version : "No approved plan";
    panel.append(heading);
    if (result.current && result.current.plan) {
      const current = document.createElement("pre");
      current.textContent = JSON.stringify(result.current.plan, null, 2);
      panel.append(current);
    }
    const editorHeading = document.createElement("h4");
    editorHeading.textContent = "Propose a plan revision";
    panel.append(editorHeading);
    const form = document.createElement("form");
    form.className = "swarm-form";
    const planInput = document.createElement("textarea");
    planInput.required = true;
    planInput.spellcheck = false;
    planInput.setAttribute("aria-label", "Hierarchical plan JSON");
    planInput.value = JSON.stringify((result.current && result.current.plan) || {
      summary: "Describe the swarm plan",
      phases: [{ id: "phase-1", title: "Phase 1", lanes: [{ id: "lane-1", title: "Lane 1", items: [{ id: "task-1", title: "First task", role: "general", acceptance: "Describe observable completion evidence" }] }] }],
    }, null, 2);
    const rationale = document.createElement("input");
    rationale.required = true;
    rationale.maxLength = 2048;
    rationale.placeholder = "Why is this plan changing?";
    rationale.setAttribute("aria-label", "Plan revision rationale");
    const submit = document.createElement("button");
    submit.className = "primary";
    submit.type = "submit";
    submit.textContent = "Save proposal";
    const status = document.createElement("span");
    status.className = "tag";
    form.append(planInput, rationale, submit, status);
    form.onsubmit = async (event) => {
      event.preventDefault();
      submit.disabled = true;
      status.textContent = "Saving proposal…";
      try {
        const plan = JSON.parse(planInput.value);
        await api("/api/swarms/" + encodeURIComponent(swarmId) + "/plan/proposals", {
          method: "POST",
          body: JSON.stringify({ base_version: Number((result.current && result.current.version) || 0), plan, rationale: rationale.value.trim() }),
        });
        panel.hidden = true;
        await showSwarmPlan(swarmId);
        $("wfStatus").textContent = "Plan proposal saved. Review it below before approval.";
      } catch (error) {
        status.textContent = error instanceof SyntaxError ? "Plan JSON is invalid." : error.message;
        submit.disabled = false;
      }
    };
    panel.append(form);
    const historyHeading = document.createElement("h4");
    historyHeading.textContent = "Revision history";
    panel.append(historyHeading);
    for (const revision of result.revisions || []) {
      const row = document.createElement("div");
      row.className = "swarm-task";
      const title = document.createElement("strong");
      title.textContent = "v" + revision.version + " · " + revision.state;
      const detail = document.createElement("p");
      detail.textContent = "Base v" + revision.base_version + " · " + (revision.rationale || "No rationale provided") + (revision.review_note ? " · " + revision.review_note : "");
      row.append(title, detail);
      if (revision.state === "proposed") {
        for (const decision of ["approve", "reject"]) {
          const review = document.createElement("button");
          review.className = decision === "approve" ? "secondary" : "danger";
          review.type = "button";
          review.textContent = decision === "approve" ? "Approve and install" : "Reject";
          review.onclick = async () => {
            if (decision === "approve" && !window.confirm("Approve and install this plan? Stale or unsafe DAG changes will be rejected.")) return;
            const note = window.prompt(decision === "approve" ? "Approval note (optional):" : "Reason for rejecting this plan:", "");
            if (note === null || (decision === "reject" && !note.trim())) return;
            review.disabled = true;
            try {
              await api("/api/swarms/" + encodeURIComponent(swarmId) + "/plan/proposals/" + encodeURIComponent(revision.id) + "/review", {
                method: "POST",
                body: JSON.stringify({ decision, note: note.trim() || null }),
              });
              panel.hidden = true;
              await showSwarmPlan(swarmId);
              $("wfStatus").textContent = decision === "approve" ? "Plan approved and installed." : "Plan proposal rejected.";
            } catch (error) { $("wfStatus").textContent = error.message; review.disabled = false; }
          };
          row.append(review);
        }
      }
      panel.append(row);
    }
  } catch (error) { panel.textContent = "Plan revisions could not be loaded: " + error.message; }
}

async function refreshAutomations() {
  try {
    const result = await api("/api/automations?all=true"); const jobs = result.data || [];
    $("automationCount").textContent = `${jobs.length} jobs`;
    $("automationList").innerHTML = jobs.map((job) => `<div class="swarm-task"><strong>${esc(job.name)}</strong><div class="tag">${esc(job.schedule_description)} · ${job.enabled ? "enabled" : "disabled"} · next ${esc(job.state?.next_run_at || "not scheduled")}</div><div class="swarm-actions"><button class="secondary" data-auto-id="${esc(job.id)}" data-auto-action="${job.enabled ? "disable" : "enable"}">${job.enabled ? "Disable" : "Enable"}</button><button class="secondary" data-auto-id="${esc(job.id)}" data-auto-action="run">Run now</button><button class="danger" data-auto-id="${esc(job.id)}" data-auto-action="remove">Delete</button></div></div>`).join("") || '<div class="state">No automations scheduled.</div>';
  } catch (error) { $("automationList").textContent = error.message; }
}
$("automationForm").onsubmit = async (event) => {
  event.preventDefault();
  const kind = $("automationPayload").value; const text = $("automationMessage").value.trim();
  try { await api("/api/automations", { method: "POST", body: JSON.stringify({ name: $("automationName").value.trim(), schedule: { kind: "cron", expr: $("automationSchedule").value.trim() }, payload: kind === "system_event" ? { kind, text } : { kind, message: text }, session_target: "isolated" }) }); $("automationForm").reset(); await refreshAutomations(); } catch (error) { $("automationStatus").textContent = error.message; }
};
$("automationRefresh").onclick = () => void refreshAutomations();
$("automationList").onclick = async (event) => {
  const button = event.target.closest("[data-auto-action]"); if (!button) return;
  const action = button.dataset.autoAction; if (action === "remove" && !window.confirm("Delete this automation and its history?")) return;
  try { await api(`/api/automations/${encodeURIComponent(button.dataset.autoId)}${action === "remove" ? "" : `/${action}`}`, { method: action === "remove" ? "DELETE" : "POST", ...(action === "remove" ? {} : { body: "{}" }) }); await refreshAutomations(); } catch (error) { $("automationStatus").textContent = error.message; }
};

async function initialize() {
  await Promise.allSettled([refreshHealth(), refreshModels(), refreshTools(), refreshThreads(), refreshMemory(), refreshReviews(), refreshWorkforce(), refreshAutomations(), refreshRecoveryRuns()]);
  const saved = storageGet("phoenix_active_thread");
  if (saved && threads.some((thread) => thread.id === saved)) await openThread(saved);
}
void initialize();
window.addEventListener("online", () => { if (projection && !terminal(projection.state) && !observation) void watchRun(projection.runId); });
window.addEventListener("pagehide", stopWatching);
