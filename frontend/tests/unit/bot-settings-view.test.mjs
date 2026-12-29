// bot-settings-view.test.mjs — the per-bot settings client, parsers and panel wiring.
//
// Three layers, in the order the data moves:
//   1. PARSERS are pure: every section is optional, a malformed payload never
//      throws, and a field the server did not send stays ABSENT (never a
//      default this build invented).
//   2. THE CLIENT is exercised against a stubbed `./http`, so the URL, verb,
//      encoding and PUT body are asserted exactly as the Gateway contract
//      states them.
//   3. THE PANEL is pinned at the source level: the shell groups the sections,
//      each form reads through useAsyncRead, saves only dirty fields through
//      the shared editor, and renders "not reported" for absent values.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const compile = (relative) =>
  ts.transpileModule(read(relative), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

function instantiate(source, { exports = {}, requireMap = {} } = {}) {
  new Function("exports", "require", source)(exports, (dependency) => {
    assert.ok(Object.hasOwn(requireMap, dependency), `Unexpected dependency: ${dependency}`);
    return requireMap[dependency];
  });
  return exports;
}

const envelope = instantiate(compile("../../src/lib/api-envelope.ts"));

/** The real bot-settings module with `./http` replaced by a recording stub. */
function fixture(respond = () => ({})) {
  const calls = [];
  const http = {
    get: async (path) => {
      calls.push({ method: "GET", path });
      return respond(path);
    },
    send: async (path, method, payload) => {
      calls.push({ method, path, payload });
      return respond(path, payload);
    },
    errMsg: (err) => (err instanceof Error ? err.message : "Something went wrong."),
  };
  const module = instantiate(compile("../../src/lib/bot-settings.ts"), {
    requireMap: { "./http": http, "./api-envelope": envelope },
  });
  return { calls, module };
}

// ── Parsers: all nine sections ────────────────────────────────────────────

test("the GET-all parser reads all nine sections and lists the ones reported", () => {
  const { module } = fixture();
  const parsed = module.parseBotSettings({
    sections: {
      general: {
        display_name: "Ada",
        role: "Engineer",
        department: "AI",
        reports_to: "lead",
        heartbeat: "5m",
        succession_fallback: "backup",
        avatar: "🤖",
      },
      instructions: { soul: "steady", instructions: "# Rules", personality: "calm" },
      chat: { reasoning_effort: "high", streaming: false, tool_call_display: "collapsed", temperature: 0 },
      memory: { enabled: true, provider: "letta", context_files: ["a.md", "b.md"] },
      voice: { enabled: false, tts_provider: "piper", wake_word: "hey phoenix" },
      tools: { enabled: ["shell"] },
      plugins: { enabled: ["git"] },
      providers: { default_provider: "local" },
      safety: { approval_required: true },
    },
  });

  assert.deepEqual(parsed.reportedSections, [
    "general",
    "instructions",
    "chat",
    "memory",
    "voice",
    "tools",
    "plugins",
    "providers",
    "safety",
  ]);
  assert.deepEqual(parsed.sections.general, {
    display_name: "Ada",
    role: "Engineer",
    department: "AI",
    reports_to: "lead",
    heartbeat: "5m",
    succession_fallback: "backup",
    avatar: "🤖",
  });
  assert.deepEqual(parsed.sections.instructions, { soul: "steady", instructions: "# Rules", personality: "calm" });
  // false and 0 are real answers, not absences.
  assert.deepEqual(parsed.sections.chat, {
    reasoning_effort: "high",
    streaming: false,
    tool_call_display: "collapsed",
    temperature: 0,
  });
  assert.deepEqual(parsed.sections.memory, { enabled: true, provider: "letta", context_files: ["a.md", "b.md"] });
  assert.deepEqual(parsed.sections.voice, { enabled: false, tts_provider: "piper", wake_word: "hey phoenix" });
  // Sections with no dedicated form yet keep the server's object verbatim.
  assert.deepEqual(parsed.sections.tools, { enabled: ["shell"] });
  assert.deepEqual(parsed.sections.plugins, { enabled: ["git"] });
  assert.deepEqual(parsed.sections.providers, { default_provider: "local" });
  assert.deepEqual(parsed.sections.safety, { approval_required: true });
});

test("a section the server did not send is absent from sections AND reportedSections", () => {
  const { module } = fixture();
  const parsed = module.parseBotSettings({ sections: { general: { role: "x" }, voice: {} } });
  assert.deepEqual(parsed.reportedSections, ["general", "voice"]);
  assert.deepEqual(parsed.sections.general, { role: "x" });
  // A reported-but-empty section stays reported: "empty" is not "missing".
  assert.deepEqual(parsed.sections.voice, {});
  assert.equal("chat" in parsed.sections, false);
  assert.equal("memory" in parsed.sections, false);
});

test("malformed payloads never throw and never invent a section", () => {
  const { module } = fixture();
  for (const junk of [
    null,
    undefined,
    42,
    "sections",
    [],
    { sections: null },
    { sections: [] },
    { sections: "general" },
    { sections: { general: "nope", chat: 7, memory: null } },
  ]) {
    const parsed = module.parseBotSettings(junk);
    assert.ok(Array.isArray(parsed.reportedSections));
    for (const section of parsed.reportedSections) {
      const value = parsed.sections[section];
      assert.ok(value && typeof value === "object" && !Array.isArray(value), `${section} must parse to an object`);
    }
  }

  const malformed = module.parseBotSettings({ sections: { general: "nope", chat: 7 } });
  // The keys were present, so they are reported as present-but-unreadable...
  assert.deepEqual(malformed.reportedSections, ["general", "chat"]);
  // ...and every field inside stays absent rather than defaulted.
  assert.deepEqual(malformed.sections.general, {});
  assert.deepEqual(malformed.sections.chat, {});
});

test("a field the server did not send stays absent, never defaulted", () => {
  const { module } = fixture();
  const general = module.parseGeneralSettings({ display_name: "Ada" });
  assert.deepEqual(general, { display_name: "Ada" });
  for (const key of ["role", "department", "reports_to", "heartbeat", "succession_fallback", "avatar"]) {
    assert.equal(key in general, false, `${key} must stay absent`);
  }

  const chat = module.parseChatSettings({ streaming: false, temperature: 0 });
  assert.deepEqual(chat, { streaming: false, temperature: 0 });

  // An empty list is the server's answer and is preserved; it is not absence.
  assert.deepEqual(module.parseMemorySettings({ context_files: [] }), { context_files: [] });
  assert.deepEqual(module.parseInstructionsSettings({}), {});
  assert.deepEqual(module.parseVoiceSettings({}), {});
});

test("unreadable field types are dropped rather than coerced", () => {
  const { module } = fixture();
  assert.deepEqual(module.parseGeneralSettings({ display_name: 42, role: "ok", avatar: ["x"] }), { role: "ok" });
  assert.deepEqual(module.parseChatSettings({ streaming: "yes", temperature: "0.5", reasoning_effort: 3 }), {});
  assert.deepEqual(module.parseMemorySettings({ context_files: ["a", 2, null, "b"] }), { context_files: ["a", "b"] });
  assert.deepEqual(module.parseMemorySettings({ context_files: "a,b" }), {});
  assert.deepEqual(module.parseVoiceSettings({ enabled: "true" }), {});
});

// ── Client: URL, verb, encoding, PUT body ──────────────────────────────────

test("the GET-all client hits /api-relative /bots/{name}/settings and encodes the name", async () => {
  const { calls, module } = fixture(() => ({ sections: { general: { role: "x" }, voice: {} } }));
  const all = await module.fetchBotSettings("a/b");
  assert.deepEqual(calls, [{ method: "GET", path: "/bots/a%2Fb/settings" }]);
  assert.deepEqual(all.reportedSections, ["general", "voice"]);
});

test("the single-section read maps the envelope and keeps unreported metadata null", async () => {
  const { calls, module } = fixture(() => ({
    section: "chat",
    value: { streaming: true },
    version: 4,
    updated_at: "2026-01-01T00:00:00Z",
  }));
  const entry = await module.fetchBotSetting("reviewer", "chat");
  assert.deepEqual(calls, [{ method: "GET", path: "/bots/reviewer/settings/chat" }]);
  assert.deepEqual(entry, {
    section: "chat",
    value: { streaming: true },
    version: 4,
    updated_at: "2026-01-01T00:00:00Z",
  });

  const bare = fixture(() => ({ value: { temperature: 0.2 } }));
  const sparse = await bare.module.fetchBotSetting("reviewer", "chat");
  assert.deepEqual(sparse, {
    section: "chat",
    value: { temperature: 0.2 },
    version: null,
    updated_at: null,
  });
});

test("save PUTs only the value, and expected_version only when one was read", async () => {
  const { calls, module } = fixture(() => ({ section: "memory", value: { enabled: true }, version: 5 }));
  const saved = await module.saveBotSetting("reviewer", "memory", { enabled: true });
  assert.deepEqual(calls[0], {
    method: "PUT",
    path: "/bots/reviewer/settings/memory",
    payload: { value: { enabled: true } },
  });
  assert.equal(saved.version, 5);
  assert.equal(saved.section, "memory");

  await module.saveBotSetting("reviewer", "memory", { enabled: false }, 5);
  assert.deepEqual(calls[1].payload, { value: { enabled: false }, expected_version: 5 });

  // null means "no version was reported" and must be omitted, not sent as null.
  await module.saveBotSetting("reviewer", "memory", {}, null);
  assert.deepEqual(calls[2].payload, { value: {} });

  // Section names travel raw; bot names are encoded.
  await module.saveBotSetting("a b", "voice", { enabled: true });
  assert.equal(calls[3].path, "/bots/a%20b/settings/voice");
});

// ── Panel wiring and the honesty pins ─────────────────────────────────────

const shell = read("../../src/components/bots/settings/BotSettingsPanel.tsx");
const editor = read("../../src/components/bots/settings/section-editor.ts");
const saveBarSource = read("../../src/components/bots/settings/section-ui.tsx");
const sectionUi = saveBarSource;
const detail = read("../../src/components/bots/BotDetailView.tsx");

const forms = {
  general: read("../../src/components/bots/settings/GeneralSettingsForm.tsx"),
  instructions: read("../../src/components/bots/settings/InstructionsEditor.tsx"),
  chat: read("../../src/components/bots/settings/ChatSettingsForm.tsx"),
  memory: read("../../src/components/bots/settings/MemoryContextPanel.tsx"),
  voice: read("../../src/components/bots/settings/VoiceSettingsPanel.tsx"),
};

test("the settings shell is mounted on the bot detail page, not orphaned", () => {
  // The shell is deferred into its own chunk; the pin is the dynamic wiring,
  // not a static import.
  assert.match(
    detail,
    /const BotSettingsPanel = dynamic\(\s*\(\) => import\("\.\/settings\/BotSettingsPanel"\)/,
  );
  assert.match(detail, /<BotSettingsPanel\s+name=\{name\}/);
});

test("the detail page registers every settings slot and mounts the logs section", () => {
  // One registration object carries all four capability slots.
  assert.match(detail, /const settingsSlots = \{/);
  assert.match(detail, /registered=\{settingsSlots\}/);
  for (const slot of ["tools", "plugins", "providers", "safety"]) {
    assert.match(detail, new RegExp(`\\b${slot}:\\s*\\(?\\s*<`), `slot ${slot} must be registered`);
  }
  // The panels are mounted with the bot name, not an empty placeholder.
  assert.match(detail, /<ProvidersKeysPanel name=\{name\} \/>/);
  assert.match(detail, /<SafetyApprovalsPanel name=\{name\} \/>/);
  // Logs is not a shell slot: it renders as its own section below the shell.
  // It is deferred into its own chunk, so the pin is the dynamic wiring.
  assert.match(
    detail,
    /const BotLogsPanel = dynamic\(\s*\(\) => import\("\.\/settings\/BotLogsPanel"\)/,
  );
  assert.match(detail, /<BotSettingsPanel[\s\S]*?\/>[\s\S]*?<BotLogsPanel\s+name=\{name\} \/>/);
});

test("the settings catalogues come from the loaded profile, never an invented catalogue", () => {
  // Every catalogue is derived from what the Gateway reported for this bot.
  assert.match(detail, /const availableToolsets\s*=\s*bot\?\.toolsets\s*\?\?\s*\[\]/);
  assert.match(detail, /const availableSkills\s*=\s*bot\?\.skills\s*\?\?\s*\[\]/);
  // The plugin catalogue is the real installation-wide read. A failed read
  // offers no names but is handed to the panel as the failure it is - never
  // rendered as an empty catalogue.
  assert.match(detail, /fetchPluginInventory/);
  assert.match(detail, /const availablePlugins = pluginCatalogue\.state === "ok" \? pluginCatalogue\.value : \[\]/);
  assert.match(detail, /catalogueError=\{pluginCatalogue\.state === "error" \? pluginCatalogue\.reason : null\}/);

  // And the panels receive those derived values, never a literal catalogue.
  assert.match(
    detail,
    /<ToolsSkillsPanel[\s\S]*?availableToolsets=\{availableToolsets\}[\s\S]*?availableSkills=\{availableSkills\}/,
  );
  assert.match(detail, /<PluginsPanel[\s\S]*?availablePlugins=\{availablePlugins\}[\s\S]*?catalogueError=/);
});

test("the shell groups the five core sections and only shows registered slots", () => {
  for (const label of [
    "Agent",
    "General",
    "Instructions",
    "Behavior",
    "Chat",
    "Memory & Context",
    "Voice",
    "Tools",
    "Plugins",
    "Providers & Keys",
    "Safety & Approvals",
  ]) {
    assert.match(shell, new RegExp(label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")), `missing nav label ${label}`);
  }
  // A slot with no registered component is absent from the nav entirely.
  assert.match(shell, /registered\?\.\[slot\.id\] !== undefined/);
  // And a plain child is accepted as one more registered block.
  assert.match(shell, /children/);
  for (const form of ["GeneralSettingsForm", "InstructionsEditor", "ChatSettingsForm", "MemoryContextPanel", "VoiceSettingsPanel"]) {
    assert.match(shell, new RegExp(`<${form}\\s+name=\\{name\\}`), `${form} must be rendered by the shell`);
  }
});

for (const [section, source] of Object.entries(forms)) {
  test(`${section} form uses the shared section editor and preserves not-reported values`, () => {
    if (section === "memory" || section === "voice") {
      assert.match(source, /<SectionSettingsPanel/);
      assert.match(source, new RegExp(`section="${section}"`));
    } else {
      assert.match(source, /useAsyncRead</);
      assert.match(source, new RegExp(`fetchBotSetting\\(name, "${section}"\\)`));
      assert.match(source, new RegExp(`useSectionEditor\\(name, "${section}", read\\)`));
      assert.match(source, /<EditorSaveBar editor=\{editor\} \/>/);
    }
    assert.match(sectionUi, /export function SectionSettingsPanel/);
    assert.match(sectionUi, /<EditorSaveBar editor=\{editor\} \/>/);
    assert.match(sectionUi, /onRetry=\{reload\}/);
    assert.match(sectionUi, /not reported/);
    // Forms never save directly: the common editor strips unchanged fields.
    assert.doesNotMatch(source, /saveBotSetting\(/);
  });
}

test("general form edits exactly the profile fields it owns", () => {
  for (const key of [
    "display_name",
    "role",
    "department",
    "reports_to",
    "heartbeat",
    "succession_fallback",
    "avatar",
  ]) {
    assert.match(forms.general, new RegExp(`"${key}"`), `general form must edit ${key}`);
  }
});

test("instructions editor exposes soul, markdown instructions, personality and a preview", () => {
  for (const key of ["soul", "instructions", "personality"]) {
    assert.match(forms.instructions, new RegExp(`"${key}"`), `instructions editor must edit ${key}`);
  }
  assert.match(forms.instructions, /Preview/);
  // The preview renders markdown through the shared lazy boundary
  // (agent-ui/LazyMarkdownMessage) so the renderer chunk is not in the boot
  // bundle; the claim is still "the preview renders markdown".
  assert.match(forms.instructions, /LazyMarkdownMessage/);
});

test("chat form exposes effort, streaming, tool-call display and temperature", () => {
  for (const key of ["reasoning_effort", "streaming", "tool_call_display", "temperature"]) {
    assert.match(forms.chat, new RegExp(`"${key}"`), `chat form must edit ${key}`);
  }
});

test("memory panel adds and removes context files and toggles the section", () => {
  for (const key of ["enabled", "provider", "context_files"]) {
    assert.match(forms.memory, new RegExp(`"${key}"`), `memory panel must edit ${key}`);
  }
  assert.match(forms.memory, /<Plus/);
  assert.match(forms.memory, /<Trash2/);
});

test("voice panel is honest about the runtime and edits the stored settings", () => {
  for (const key of ["enabled", "tts_provider", "wake_word"]) {
    assert.match(forms.voice, new RegExp(`"${key}"`), `voice panel must edit ${key}`);
  }
  // Status comes from the live capability report; the panel never claims an
  // engine on its own and no longer asserts the runtime is missing outright.
  // (Premise updated with the capability-driven panel: the old copy was stale.)
  assert.match(forms.voice, /getCapabilities/);
  assert.match(forms.voice, /No speech engine is available/);
  assert.doesNotMatch(forms.voice, /not yet available/);
});

test("the shared editor sends only changed fields with the version it read", () => {
  assert.match(editor, /changedSettingFields\(draft, entry\.value\)/);
  assert.match(editor, /saveBotSetting\([\s\S]*?dirtyFields as SectionValueMap/);
  assert.match(editor, /entry\.version \?\? undefined/);
  assert.match(editor, /errMsg\(err\)/);
  assert.match(editor, /if \(Object\.keys\(dirtyFields\)\.length === 0\) return;/);
});

test("the save bar is disabled while clean or saving and names the failure", () => {
  assert.match(saveBarSource, /disabled=\{!props\.dirty \|\| props\.saving\}/);
  assert.match(saveBarSource, /No changes to save\./);
  assert.match(saveBarSource, /Only the fields you changed are sent\./);
  assert.match(saveBarSource, /The save was refused/);
});
