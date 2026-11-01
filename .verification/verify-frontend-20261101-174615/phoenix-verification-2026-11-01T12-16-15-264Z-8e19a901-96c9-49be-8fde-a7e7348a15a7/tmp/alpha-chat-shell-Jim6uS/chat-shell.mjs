/**
 * Chat-shell derivations: what may be *claimed* about a bot, a project and a
 * conversation, and what must be rendered as unknown instead.
 *
 * Every helper here is pure. The components under `components/chat-shell/` call
 * these and render the result, so the rule "a number the server did not send is
 * never a number" is enforced in one testable file rather than in each JSX
 * branch where it would be forgotten.
 *
 * The three-state vocabulary used throughout:
 *
 *   - a **measured** value is one the Gateway returned. It is rendered as
 *     itself, including a genuine `0`, because `0` is a measurement;
 *   - **not reported** means the field was absent. It is rendered as words,
 *     never as `0`, `""` or an empty list;
 *   - **unreadable** means a read failed, or answered in a shape this build
 *     cannot interpret. It is rendered as a failure with the server's reason.
 *
 * Those are three different claims and collapsing any two of them is the defect
 * class this module exists to prevent.
 */
import { DEFAULT_AGENT_NAME } from "./default-agent.mjs";
import { absoluteStamp, isRecent, PRESENCE_WINDOW_SECONDS, relTime } from "./time.mjs";
import { listProjectAgents } from "./projects.mjs";
import { threadTitle } from "./threads-ext.mjs";
/* ── counts ─────────────────────────────────────────────────────────────── */
/**
 * The marker for a value the Gateway did not report.
 *
 * A distinct symbol rather than `-1` or `0`, so no arithmetic downstream can
 * turn "unknown" into a number by accident.
 */
export const NOT_REPORTED = Symbol.for("alpha.chat-shell.notReported");
/**
 * Read a count out of a server payload.
 *
 * `null`, `undefined`, a non-number and a non-finite number are all
 * "not reported". A genuine `0` is returned as `0` — the live Gateway sends
 * `{"completed":0,"failed":0,"total_runs":0}` for a bot that has never run, and
 * turning that into "not reported" would be a different lie.
 */
export function measuredCount(value) {
    return typeof value === "number" && Number.isFinite(value) ? value : NOT_REPORTED;
}
/** A measured number, or `null`. The shape the `number | null` props use. */
export function countOrNull(value) {
    const n = measuredCount(value);
    return n === NOT_REPORTED ? null : n;
}
/** `true` only for a real measurement. */
export function isMeasured(value) {
    return typeof value === "number" && Number.isFinite(value);
}
/**
 * The text a count renders as.
 *
 * The measured and unreported cases are deliberately *not* interchangeable
 * strings, and a measured `0` renders as "0" rather than as the empty string
 * or an em dash that a caller might mistake for the unknown case.
 */
export function countText(value) {
    if (isMeasured(value))
        return String(value);
    return "not reported";
}
/** The tooltip for a count cell: states where the number came from. */
export function countTitle(value, source) {
    return isMeasured(value)
        ? `${source}: the Gateway reported ${value}.`
        : `${source}: the Gateway did not report a value. This is not a measurement of zero.`;
}
export function botPresence(bot, now = Date.now()) {
    const raw = bot.last_active ?? null;
    if (raw === null || raw === undefined || raw === "") {
        return {
            state: "unrecorded",
            label: "presence not reported",
            raw: null,
        };
    }
    // `relTime` returns null for a value it cannot read. A present-but-unreadable
    // timestamp is neither "recent" nor a known idle instant, so it is reported
    // as unrecorded rather than silently drawn as an idle dot.
    const since = relTime(raw, now);
    if (since === null) {
        return { state: "unrecorded", label: "presence not reported", raw: null };
    }
    if (isRecent(raw, PRESENCE_WINDOW_SECONDS, now)) {
        return { state: "recent", label: "seen working just now", raw };
    }
    return { state: "idle", label: `last seen ${since}`, raw };
}
/**
 * The dot class for a presence reading.
 *
 * `unrecorded` is a hollow ring, not a grey fill: a grey filled dot next to
 * "recent" would be read as "offline", which is a claim the Gateway never made.
 */
export function presenceDotClass(state) {
    if (state === "recent")
        return "bg-emerald-500";
    if (state === "idle")
        return "bg-muted-foreground/50";
    return "bg-transparent ring-1 ring-border";
}
/** The tooltip behind a presence dot; always names what it is based on. */
export function presenceTitle(view, windowSeconds = PRESENCE_WINDOW_SECONDS) {
    if (view.state === "recent") {
        return `Working within the last ${windowSeconds} seconds, read from the Gateway's last_active. A display reading, not a health verdict.`;
    }
    if (view.state === "idle") {
        return view.raw
            ? `Not seen in the last ${windowSeconds} seconds. Last active: ${absoluteStamp(view.raw) ?? String(view.raw)}.`
            : "Not seen recently. The Gateway reported no readable last_active.";
    }
    return "The Gateway reported no last_active for this bot, so no presence is drawn. This is not an offline reading.";
}
/**
 * The server's own status enum, read as an enum.
 *
 * `normalizeBot` in `lib/bots.ts` already substitutes the string "active" for a
 * row that carried no `status` at all. That substitution is invisible from
 * here, so a bare enum is never rendered as a green/amber/red verdict on this
 * surface: the rail shows presence (which is derived) and, separately, the
 * literal status string in words, so a substituted default is visible as the
 * word "active" rather than as a badge colour.
 */
export function botStatusText(status) {
    const text = typeof status === "string" ? status.trim() : "";
    return text || "status not reported";
}
/**
 * Read only the rail's crew facts.
 *
 * Do not call `projectThreads()` here. The rail already receives the complete
 * loaded conversation list from its parent, so re-reading up to 500 rows per
 * project created an unnecessary N+1 burst on every chat load. The project
 * detail panel remains the owner of a project's separately paginated history.
 *
 * `leadsSelectedBot` is `null` for a null bot name — with no bot selected the
 * question is not asked, and answering "no" would claim the project belongs to
 * nobody.
 */
export async function readProjectRailRows(projects, botName, deadlineMs = 8000) {
    return Promise.all(projects.map(async (project) => {
        const crew = await withDeadline(listProjectAgents(project.id), deadlineMs).then((members) => ({
            members: members.map((member) => member.bot_name),
            error: null,
        }), (error) => ({
            members: null,
            error: error instanceof Error ? error.message : String(error),
        }));
        return {
            projectId: project.id,
            conversationCount: null,
            conversationError: null,
            members: crew.members,
            crewError: crew.error,
            leadsSelectedBot: botName === null ? null : crew.members === null ? null : crew.members.includes(botName),
        };
    }));
}
/** Count only conversations in the thread list currently loaded by ChatView. */
export function countLoadedProjectConversations(threads) {
    const counts = new Map();
    for (const thread of threads) {
        if (thread.projectId) {
            counts.set(thread.projectId, (counts.get(thread.projectId) ?? 0) + 1);
        }
    }
    return counts;
}
function withDeadline(work, ms) {
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("Timed out reading this project's team.")), ms);
        work.then((value) => {
            clearTimeout(timer);
            resolve(value);
        }, (error) => {
            clearTimeout(timer);
            reject(error);
        });
    });
}
/**
 * Look one project's rail row up.
 *
 * A project id that is not in `rows` means the per-project reads have not
 * produced a row for it YET - which is the normal state on the rail's first
 * paint, before any `GET /projects/{id}/threads` has answered. It does not
 * mean a read failed.
 *
 * So the fallback carries `null` in both error fields, never a sentence. The
 * earlier version answered `"This project's facts were not read."` and
 * `"This project's team was not read."`, which asserts a failure that was never
 * attempted and painted a red alert on the rail before the operator had done
 * anything. `null` is the shape this file already uses for "the server did not
 * say", and the renderer distinguishes it from a real error.
 */
export function railRowFor(rows, projectId) {
    return (rows.find((row) => row.projectId === projectId) ?? {
        projectId,
        conversationCount: null,
        conversationError: null,
        members: null,
        crewError: null,
        leadsSelectedBot: null,
    });
}
/**
 * Split a bot's conversations into the standalone group and one bucket per
 * project.
 *
 * Two rules carried over from the existing sidebar grouping, because dropping a
 * conversation is a worse failure than labelling it thinly:
 *
 *   - a conversation with no project is a real state, not an error, so it gets
 *     its own group rather than being folded into an arbitrary project;
 *   - a conversation whose project id is not in the loaded list is still
 *     shown, under its raw id, flagged `known: false` — an unreadable project
 *     name must not cost the user their conversation.
 *
 * The returned `projects` list is ordered by the caller's `projects` array so
 * the rail's order is the server's order, and unknown ids are appended after.
 */
export function groupConversations(threads, projects) {
    const nameById = new Map(projects.map((project) => [project.id, project.name]));
    const standalone = [];
    const byProject = new Map();
    const order = [];
    for (const thread of threads) {
        const projectId = typeof thread.projectId === "string" ? thread.projectId : "";
        if (!projectId) {
            standalone.push(thread);
            continue;
        }
        if (!byProject.has(projectId)) {
            byProject.set(projectId, []);
            order.push(projectId);
        }
        byProject.get(projectId).push(thread);
    }
    // Server order first, then any project id the server did not list.
    const ids = [
        ...projects.map((project) => project.id).filter((id) => byProject.has(id)),
        ...order.filter((id) => !projects.some((project) => project.id === id)),
    ];
    return {
        standalone: { projectId: "", name: null, known: true, items: standalone },
        projects: ids.map((projectId) => ({
            projectId,
            name: nameById.get(projectId) ?? null,
            known: nameById.has(projectId),
            items: byProject.get(projectId) ?? [],
        })),
    };
}
/**
 * Conversations for one bot, plus what was excluded and why.
 *
 * A thread with no owner at all belongs to the Lead Agent's space, so it is
 * included in the unscoped "all bots" view and excluded from every named bot's
 * space. Dropping it from a bot's list would be right; silently lending it to
 * that bot would be a claim nobody made. `unowned` is reported so the caller
 * can say how many conversations it is not showing rather than implying the
 * number shown is the whole story.
 */
export function scopeConversations(threads, ownerOf, botName) {
    let unowned = 0;
    const scoped = [];
    for (const thread of threads) {
        const owner = ownerOf(thread);
        if (owner === null) {
            unowned += 1;
            if (botName === null)
                scoped.push(thread);
            continue;
        }
        if (botName === null || owner === botName)
            scoped.push(thread);
    }
    return { threads: scoped, unowned };
}
/** Sort newest first by the server's own `updated_at`; undated rows sort last. */
export function byRecency(rows) {
    return [...rows].sort((a, b) => (b.updated_at || "").localeCompare(a.updated_at || ""));
}
/**
 * Project conversations as rows with honest relative times.
 *
 * `ProjectThreadResponse.created_at`/`updated_at` default to `""` on the server
 * (`projects.py:91-95`), so an undated row is common rather than exceptional.
 * Such a row says "time not reported"; it is never given `new Date("")`, which
 * is the epoch and would claim the conversation happened in 1970.
 */
export function projectConversationRows(threads, now = Date.now()) {
    return byRecency(threads).map((thread) => {
        const relative = relTime(thread.updated_at || thread.created_at, now);
        const absolute = absoluteStamp(thread.updated_at || thread.created_at);
        return {
            threadId: thread.thread_id,
            displayName: thread.display_name && thread.display_name.trim() ? thread.display_name : null,
            updatedAt: thread.updated_at || thread.created_at || "",
            relative,
            absolute,
            whenText: relative ?? "time not reported",
        };
    });
}
/**
 * One line naming the bot, the project and the conversation, assembled only
 * from parts that are actually known.
 *
 * Every branch is written out rather than joined from optional fragments,
 * because a fragment-dropping join produces exactly the false claim this
 * module exists to prevent: dropping "in project X" reads as "there is no
 * project", and dropping the bot name reads as "you are talking to nobody".
 */
export function contextSentence(input) {
    const bot = input.botName && input.botName.trim() ? input.botName : null;
    const project = input.projectName && input.projectName.trim() ? input.projectName : null;
    const conversation = input.conversationTitle && input.conversationTitle.trim() ? input.conversationTitle : null;
    const who = bot
        ? `You are talking to ${bot}.`
        : `You are talking to ${DEFAULT_AGENT_NAME}, which auto-routes.`;
    const where = project ? ` This conversation is in project ${project}.` : " This conversation is not in any project.";
    const what = conversation
        ? ` You are in ${conversation}.`
        : " This is a new conversation with nothing sent yet.";
    return {
        text: `${who}${where}${what}`,
        botKnown: bot !== null,
        projectKnown: project !== null,
        conversationKnown: conversation !== null,
    };
}
/** The title of a thread, or `null` when the Gateway never named it. */
export function conversationTitle(thread) {
    if (!thread)
        return null;
    const title = threadTitle(thread);
    if (!title || title === "Untitled")
        return null;
    return title;
}
export const UNAVAILABLE_SOURCES = {
    projectFiles: {
        what: "Project files",
        reason: "The Gateway lists files per conversation, not per project, so there is no honest project-level file count. Nothing is shown here rather than a number that would be a sum over reads that may have failed.",
        missingRoute: "GET /api/projects/{id}/files",
        actualRoute: "GET /api/threads/{thread_id}/uploads/list",
    },
    projectTaskList: {
        what: "The project task list",
        reason: "There is no project task-list route. The counts below come from the project state digest, which is a different measurement from a list of tasks.",
        missingRoute: "GET /api/projects/{id}/tasks",
    },
};
/**
 * The starter actions offered on the empty state.
 *
 * Every one is a real route with a real body:
 *
 *   - `GET  /api/agents`                    read the Gateway's agent roster
 *   - `GET  /api/skills`                    read the installed skills
 *   - `GET  /api/models`                    read the model catalog
 *   - `POST /api/projects/{id}/phase`       record a phase on this project
 *
 * There is no "start a run" action here: the run boundary takes a real prompt,
 * and a button that invented one would be a request nobody made. The phase
 * action is the only mutation, and it is only offered when a project is
 * actually selected — it is meaningless without a project id.
 */
export function starterActions(projectId) {
    const actions = [
        {
            id: "read-agents",
            label: "Read the agent roster",
            method: "GET",
            path: "/agents",
            route: "GET /api/agents",
            body: {},
            hint: "Lists the agents this Gateway can reach. No state is changed.",
        },
        {
            id: "read-skills",
            label: "List installed skills",
            method: "GET",
            path: "/skills",
            route: "GET /api/skills",
            body: {},
            hint: "Lists the skills installed on this installation. No state is changed.",
        },
        {
            id: "read-models",
            label: "Show the model catalog",
            method: "GET",
            path: "/models",
            route: "GET /api/models",
            body: {},
            hint: "Lists the models the Gateway can currently build. No state is changed.",
        },
    ];
    if (projectId) {
        actions.push({
            id: "set-phase",
            label: "Record a project phase",
            method: "POST",
            path: `/projects/${encodeURIComponent(projectId)}/phase`,
            route: `POST /api/projects/${encodeURIComponent(projectId)}/phase`,
            body: { phase: "planning" },
            hint: "Writes phase=planning on this project through the real route. Nothing else changes.",
        });
    }
    return actions;
}
/**
 * Fold a read into a section state.
 *
 * `unavailable` is distinct from `ok` on purpose: a section whose source the
 * Gateway does not expose is not an empty section, and drawing it as one tells
 * the user "this project has no files", which is a false claim about a project.
 */
export function sectionState(state, data = null, error = null) {
    return { availability: state, data, error };
}
export function projectQuickActions(projectId, phase) {
    const noProject = "Select a project first — this action is scoped to one.";
    const hasProject = Boolean(projectId);
    const hasPhase = Boolean(phase && phase.trim());
    return [
        {
            id: "conversations",
            label: "Read this project's conversations",
            route: hasProject ? `GET /api/projects/${encodeURIComponent(projectId)}/threads` : "GET /api/projects/{id}/threads",
            method: "GET",
            enabled: hasProject,
            reason: hasProject ? null : noProject,
        },
        {
            id: "crew",
            label: "Read the project crew",
            route: hasProject ? `GET /api/projects/${encodeURIComponent(projectId)}/crew` : "GET /api/projects/{id}/crew",
            method: "GET",
            enabled: hasProject,
            reason: hasProject ? null : noProject,
        },
        {
            id: "approvals",
            label: "Read open approvals",
            route: hasProject ? `GET /api/projects/${encodeURIComponent(projectId)}/approvals` : "GET /api/projects/{id}/approvals",
            method: "GET",
            enabled: hasProject,
            reason: hasProject ? null : noProject,
        },
        {
            id: "set-phase",
            label: "Record the current phase",
            route: hasProject ? `POST /api/projects/${encodeURIComponent(projectId)}/phase` : "POST /api/projects/{id}/phase",
            method: "POST",
            enabled: hasProject && hasPhase,
            reason: !hasProject ? noProject : !hasPhase ? "The project has no phase recorded, and the route rejects an empty one." : null,
        },
    ];
}
/* ── project status ─────────────────────────────────────────────────────── */
/**
 * A project's own `status` string, read as a string.
 *
 * `toProject` in `lib/projects.ts` maps an absent status to `""`, so this
 * renders "status not reported" rather than inventing a word. The word is
 * deliberately uncoloured: a colour would assert a liveness verdict the read
 * did not support, which is how an emerald dot came to sit on a field the
 * server had never filled in.
 */
export function projectStatusText(status) {
    const text = typeof status === "string" ? status.trim() : "";
    return text || "status not reported";
}
/**
 * The tone for a project status word, or `undefined` when none is earned.
 *
 * Only `"active"` earns green. Every other word — including an absent one,
 * which reaches here as `""` — is grey, because the Gateway's project status
 * is a lifecycle label, not a health verdict: `"paused"` and `"done"` are
 * both fine states and neither is a warning.
 */
export function projectStatusTone(status) {
    return typeof status === "string" && status.trim() === "active" ? "green" : undefined;
}
/**
 * Collapse a bot roster to one row per bot.
 *
 * The roster can legitimately arrive with the same bot more than once: it is
 * assembled from more than one source (the bot registry and a project/crew
 * membership read), and a bot that is both a registry entry and a project
 * member appears twice. Rendered as-is that is a visible defect - the same
 * specialist listed twice, with two rows both claiming the selection, and
 * React logging a duplicate-key warning because the rows key on `name`.
 *
 * Identity is `name`, because that is what the selection compares against and
 * what the row keys on; two entries with the same name are the same bot as far
 * as this UI is concerned.
 *
 * FIRST WINS, deliberately. A later duplicate is not a fresher read of the same
 * bot in any way this UI can verify, and preferring the last would let a
 * membership projection silently overwrite the registry's own record. Keeping
 * the first also keeps the render order stable, so a re-read that reorders the
 * array cannot make rows jump.
 *
 * A row with no usable name is DROPPED rather than rendered: a nameless entry
 * cannot be selected, cannot be keyed, and would render as a blank row that
 * looks like a loading artefact. Dropping is a smaller lie than showing an
 * unselectable empty row.
 */
export function dedupeBots(bots) {
    const seen = new Set();
    const out = [];
    for (const bot of bots) {
        const name = typeof bot?.name === "string" ? bot.name.trim() : "";
        if (!name || seen.has(name))
            continue;
        seen.add(name);
        out.push(bot);
    }
    return out;
}
