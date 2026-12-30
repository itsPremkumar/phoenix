import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) =>
  readFileSync(new URL(`../../src/components/agents/shared/${path}`, import.meta.url), "utf8");
const readType = (path) =>
  readFileSync(new URL(`../../src/types/${path}`, import.meta.url), "utf8");

test("shared agent types are exported", () => {
  const types = readType("agents.ts");
  for (const name of ["AgentStatus", "AttentionKind", "AgentRosterItem"]) {
    assert.match(types, new RegExp(`export (type|interface) ${name}`), name);
  }
});

test("status dot never relies on color alone", () => {
  const dot = read("StatusDot.tsx");
  assert.match(dot, /role="img"/);
  assert.match(dot, /aria-label=/);
});

test("attention badge caps its count and names its kind", () => {
  const badge = read("AttentionBadge.tsx");
  assert.match(badge, /99\+/);
  // The name is carried by the badge's own content (a visually-hidden label),
  // not by aria-label on a generic span.
  assert.match(badge, /sr-only/);
  assert.match(badge, /ATTENTION_KIND_LABELS\[kind\]/);
});

test("agent card is a real keyboard target", () => {
  const card = read("AgentCard.tsx");
  assert.match(card, /<button|role="button"/);
  assert.match(card, /onKeyDown|type="button"/);
});

test("machine group exposes a disclosure", () => {
  const group = read("MachineGroup.tsx");
  assert.match(group, /aria-expanded=/);
});
