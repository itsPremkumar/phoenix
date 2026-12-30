import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { VoiceSettingsPanel } from "@/components/bots/settings/VoiceSettingsPanel";

const mocks = vi.hoisted(() => ({
  fetchBotSetting: vi.fn(),
  getCapabilities: vi.fn(),
}));

// Only the two transports are mocked; the rest of each module stays real.
vi.mock("@/lib/bot-settings", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/bot-settings")>();
  return { ...actual, fetchBotSetting: mocks.fetchBotSetting };
});

vi.mock("@/lib/multimodal", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/multimodal")>();
  return { ...actual, getCapabilities: mocks.getCapabilities };
});

const entry = {
  section: "voice",
  value: { enabled: true, tts_provider: "sherpa", wake_word: "hey phoenix" },
  version: 3,
  updated_at: null,
};

const row = (capability: string, engine: string, status: string, detail = "") => ({
  capability,
  tier: "T0",
  engine,
  status,
  detail,
});
const report = (rows: ReturnType<typeof row>[]) => ({ rows, voice: { enabled: false }, note: "" });

beforeEach(() => {
  vi.clearAllMocks();
  mocks.fetchBotSetting.mockResolvedValue(entry);
});

describe("VoiceSettingsPanel", () => {
  it("reports the local engine only when the capability row says available", async () => {
    mocks.getCapabilities.mockResolvedValue(
      report([row("tts", "sherpa", "available", "kokoro-82m int8")]),
    );
    render(<VoiceSettingsPanel name="test-bot" />);
    expect(await screen.findByText(/Local speech engine is available/)).toBeInTheDocument();
  });

  it("claims no engine when the report says not_configured", async () => {
    mocks.getCapabilities.mockResolvedValue(
      report([row("tts", "sherpa", "not_configured", "set tools.speech_models_dir")]),
    );
    render(<VoiceSettingsPanel name="test-bot" />);
    expect(await screen.findByText(/No speech engine is available/)).toBeInTheDocument();
    expect(screen.queryByText(/Local speech engine is available/)).toBeNull();
  });
});
