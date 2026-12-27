import { get, send, asList, pick } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/frontend/src/lib/__render_stub_http.mjs";
export async function channelStatus() {
    // No try/catch on purpose: a failure must reject with the server's reason,
    // so `[]` can only ever mean "the server said there are no channels"
    // (frontend/src/AGENTS.md → Client honesty rules). Both callers already
    // handle rejection — ChannelsSection.tsx routes it to setError, and the
    // system.ts:68 probe turns it into ok:false with the real message.
    const d = await get("/channels");
    const channels = d["channels"];
    // The Gateway reports channel state as a map keyed by channel id
    // (`{channels: {slack: {enabled, running}}}`), not as an array, so the
    // array-only envelope reader would silently yield nothing here. Fold the
    // map into the entry shape the mapping below already understands, with the
    // key winning as the channel name; array/envelope payloads keep their path.
    const list = channels && typeof channels === "object" && !Array.isArray(channels)
        ? Object.entries(channels).map(([name, value]) => ({
            ...(value && typeof value === "object" ? value : {}),
            name,
        }))
        : asList(channels ?? d, ["channels", "data"]);
    if (list.length === 0)
        return [];
    return list.map((c) => {
        const enabled = Boolean(pick(c, ["enabled"], false));
        const state = String(pick(c, ["status", "state"], ""));
        // Two roster shapes exist. The Rust route
        // (phoenix_channels::routes::list_channels) sends
        // `{id, state, enabled, respond_to, allowed_users}` where `state` is the
        // adapter health ("ok" | "degraded" | "unavailable"); the older Gateway map
        // sends `{enabled, running}` keyed by channel name. An explicit running flag
        // wins; otherwise the adapter counts as running when its config is enabled
        // and its health is not `unavailable`.
        const explicitRunning = pick(c, ["connected", "running"], undefined);
        const connected = typeof explicitRunning === "boolean" ? explicitRunning : enabled && state !== "unavailable";
        return {
            // `id` is the row's only identifier; it is also what /channels/{id}/restart addresses.
            name: String(pick(c, ["id", "name", "channel"], "")),
            enabled,
            connected,
            status: state,
        };
    });
}
export async function restartChannel(name) {
    const d = await send(`/channels/${encodeURIComponent(name)}/restart`, "POST", {});
    return String(pick(d, ["message", "status"], "Restart requested."));
}
export async function listProviders() {
    // Backend: GET /api/channels/providers -> {enabled, providers}
    // Rejects on failure: an empty catalog must mean the server listed no
    // providers, not that the call failed (frontend/src/AGENTS.md → Client
    // honesty rules).
    const d = await get("/channels/providers");
    return {
        enabled: typeof d["enabled"] === "boolean" ? d["enabled"] : null,
        providers: asList(d, ["providers", "data"]).map((p) => ({
            id: String(pick(p, ["id", "provider"], "")),
            name: String(pick(p, ["name", "display_name"], "")),
            description: String(pick(p, ["description"], "")),
            configured: Boolean(pick(p, ["configured", "connected"], false)),
            // `connectable: false` is the server refusing the connect outright; an
            // absent flag is unknown (null), never silently false.
            connectable: typeof p["connectable"] === "boolean" ? p["connectable"] : null,
            unavailableReason: typeof p["unavailable_reason"] === "string" && p["unavailable_reason"].length > 0
                ? p["unavailable_reason"]
                : null,
            credentialFields: asList(p["credential_fields"], ["fields"])
                .map((f) => ({
                name: String(pick(f, ["name"], "")),
                label: String(pick(f, ["label", "name"], "")),
                type: String(pick(f, ["type"], "text")),
                required: Boolean(pick(f, ["required"], false)),
            }))
                .filter((f) => f.name !== ""),
            credentialValues: stringRecord(p["credential_values"]),
        })),
    };
}
/** A plain string→string record; non-string entries are dropped, not stringified. */
function stringRecord(value) {
    if (!value || typeof value !== "object" || Array.isArray(value))
        return {};
    const out = {};
    for (const [k, v] of Object.entries(value)) {
        if (typeof v === "string")
            out[k] = v;
    }
    return out;
}
/**
 * Save one provider's runtime credentials
 * (`POST /api/channels/{provider}/runtime-config`).
 *
 * Admin-only on the Gateway; a non-admin caller receives the server's own
 * refusal as the rejection, which the form shows instead of a silent no-op.
 * The response is the provider row re-read *after* the write, so the caller
 * renders the server's `configured` verdict rather than assuming the save
 * took. A secret field posted back while still masked (`********`) reuses the
 * stored value (backend `_required_runtime_values`), so "leave it as shown,
 * change one field" works.
 */
export async function saveChannelRuntimeConfig(provider, values) {
    const d = await send(`/channels/${encodeURIComponent(provider)}/runtime-config`, "POST", { values });
    return {
        provider: String(pick(d, ["provider"], provider)),
        configured: Boolean(pick(d, ["configured"], false)),
    };
}
export async function listConnections() {
    // Backend: GET /api/channels/connections -> {connections}
    // Rejects on failure: `[]` must mean the server listed no connections, not
    // that the call failed (frontend/src/AGENTS.md → Client honesty rules).
    const d = await get("/channels/connections");
    return asList(d, ["connections", "data"]).map((c, i) => ({
        id: String(pick(c, ["id", "connection_id"], `conn-${i}`)),
        provider: String(pick(c, ["provider"], "")),
        label: String(pick(c, ["label", "name"], "")),
        status: String(pick(c, ["status", "state"], "")),
    }));
}
export async function connectProvider(provider) {
    // Backend: POST /api/channels/{provider}/connect -> {mode, url?, code, instruction, ...}
    return send(`/channels/${encodeURIComponent(provider)}/connect`, "POST", {});
}
/** Build and register the live adapter from the stored credentials, no restart. */
export async function activateChannel(provider) {
    return send(`/channels/${encodeURIComponent(provider)}/activate`, "POST", {});
}
/** Redeem a binding code into a durable channel connection (the adapter-side seam). */
export async function disconnectConnection(connectionId) {
    // Backend: DELETE /api/channels/connections/{connection_id} (204)
    await send(`/channels/connections/${encodeURIComponent(connectionId)}`, "DELETE");
}
export async function larkStatus() {
    // Rejects on failure so a dead Gateway cannot masquerade as "Lark not
    // configured"; `null` remains only for a real empty response body.
    return await get("/integrations/lark/status");
}
