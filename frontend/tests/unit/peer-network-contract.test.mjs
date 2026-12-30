// peer-network-contract.test.mjs — the peer detail and trust/auto-reply PATCH
// envelopes are mapped, never mistaken for a full peer card.
//
// `peer_detail` answers `{peer_id, pairing, trust, auto_reply}` and the PATCHes
// answer a ledger record `{id, collection, state, version, body, ...}`. The
// client used to read `response.peer` from both, which produced a blank Peer
// (empty name, empty agent_id) that the UI would render as a real one.

import assert from "node:assert/strict";
import test from "node:test";
import { createRouteMapHttpStub } from "../support/http-answer-harness.mjs";
import { instantiateCommonJsFile } from "../support/transitive-import-stubs.mjs";

function loadPeerNetwork(routes) {
  return instantiateCommonJsFile("../../src/lib/peer-network.ts", import.meta.url, {
    "./http": createRouteMapHttpStub(routes, { allowSend: true }),
  });
}

const PAIRING = {
  peer_id: "peer-a",
  state: "paired",
  scope: "chat",
  hide_from_ui: false,
  paired_at: "2026-01-01T00:00:00Z",
  revoked_at: null,
};

test("peer detail maps the {pairing, trust, auto_reply} envelope", async () => {
  const { fetchPeer } = loadPeerNetwork({
    "/peer-network/peers/peer-a": {
      peer_id: "peer-a",
      pairing: PAIRING,
      trust: {
        peer_id: "peer-a",
        trust: "blocked",
        note: "manual block",
        updated_at: "2026-01-02T00:00:00Z",
      },
      auto_reply: { peer_id: "peer-a", enabled: true, updated_at: "2026-01-03T00:00:00Z" },
    },
  });
  const detail = await fetchPeer("peer-a");
  assert.equal(detail.peer_id, "peer-a");
  assert.deepEqual(detail.pairing, PAIRING);
  assert.deepEqual(detail.trust, {
    peer_id: "peer-a",
    trust: "blocked",
    note: "manual block",
    updated_at: "2026-01-02T00:00:00Z",
  });
  assert.deepEqual(detail.auto_reply, {
    peer_id: "peer-a",
    enabled: true,
    updated_at: "2026-01-03T00:00:00Z",
  });
});

test("peer detail keeps absent trust and auto-reply rows null, not blank strings", async () => {
  const { fetchPeer } = loadPeerNetwork({
    "/peer-network/peers/peer-a": {
      peer_id: "peer-a",
      pairing: PAIRING,
      trust: null,
      auto_reply: null,
    },
  });
  const detail = await fetchPeer("peer-a");
  assert.equal(detail.trust, null);
  assert.equal(detail.auto_reply, null);
});

test("a trust PATCH unwraps the ledger record body", async () => {
  const { setPeerTrust } = loadPeerNetwork({
    "PATCH /peer-network/peers/peer-a/trust": {
      id: "peer-a",
      collection: "peer_trust",
      state: "blocked",
      version: 3,
      body: { peer_id: "peer-a", trust: "blocked", note: null, updated_at: "2026-01-02T00:00:00Z" },
      created_at: "2026-01-01T00:00:00Z",
      updated_at: "2026-01-02T00:00:00Z",
    },
  });
  const state = await setPeerTrust("peer-a", "blocked");
  assert.equal(state.trust, "blocked");
  assert.equal(state.peer_id, "peer-a");
});

test("an auto-reply PATCH unwraps the ledger record body", async () => {
  const { setPeerAutoReply } = loadPeerNetwork({
    "PATCH /peer-network/peers/peer-a/auto-reply": {
      id: "peer-a",
      collection: "peer_auto_reply",
      state: "enabled",
      version: 1,
      body: { peer_id: "peer-a", enabled: true, updated_at: "2026-01-03T00:00:00Z" },
      created_at: "2026-01-03T00:00:00Z",
      updated_at: "2026-01-03T00:00:00Z",
    },
  });
  const state = await setPeerAutoReply("peer-a", true);
  assert.equal(state.enabled, true);
});

test("a PATCH answer without a record body rejects instead of fabricating a peer", async () => {
  const { setPeerTrust, setPeerAutoReply } = loadPeerNetwork({
    "PATCH /peer-network/peers/peer-a/trust": { status: "ok" },
    "PATCH /peer-network/peers/peer-a/auto-reply": { id: "peer-a", body: null },
  });
  await assert.rejects(() => setPeerTrust("peer-a", "blocked"), /did not return the trust record/);
  await assert.rejects(
    () => setPeerAutoReply("peer-a", true),
    /did not return the auto-reply record/,
  );
});
