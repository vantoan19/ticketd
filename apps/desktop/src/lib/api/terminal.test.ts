import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@/lib/api/bridge-failure";
import { terminalClient, type TerminalStreamEvent } from "@/lib/api/terminal";

const channelInstances = vi.hoisted(
  () => [] as Array<{ onmessage?: ((payload: unknown) => void) | undefined }>,
);

vi.mock("@tauri-apps/api/core", () => ({
  Channel: class MockChannel {
    onmessage?: (payload: unknown) => void;
    constructor() {
      channelInstances.push(this);
    }
  },
}));

vi.mock("@/lib/api/bridge-failure", () => ({
  invoke: vi.fn(),
}));

describe("terminalClient Zod boundary validation", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    channelInstances.length = 0;
  });

  it("parses valid terminal responses and gracefully returns [] when list receives undefined", async () => {
    const sampleInfo = {
      id: "term-1",
      owner: { kind: "ticket" as const, id: "T-1" },
      folder: "/tmp/project",
      shell_name: "zsh",
      title: "zsh",
      status: { kind: "running" as const },
      hidden_from_agents: false,
      order: 0,
    };

    vi.mocked(invoke).mockResolvedValueOnce(undefined);
    await expect(terminalClient.list()).resolves.toEqual([]);

    vi.mocked(invoke).mockResolvedValueOnce([sampleInfo]);
    await expect(terminalClient.list()).resolves.toEqual([sampleInfo]);

    vi.mocked(invoke).mockResolvedValueOnce(sampleInfo);
    const events: TerminalStreamEvent[] = [];
    const spawned = await terminalClient.spawn(
      { kind: "ticket", id: "T-1" },
      { cols: 80, rows: 24 },
      (ev) => events.push(ev),
    );
    expect(spawned).toEqual(sampleInfo);

    // Channel ignores malformed payloads and delivers valid stream events.
    const channel = channelInstances[0]!;
    channel.onmessage?.({ kind: "unknown", id: "term-1" });
    channel.onmessage?.({ kind: "exit", id: "term-1", code: "bad" });
    expect(events).toEqual([]);

    const validEvent: TerminalStreamEvent = {
      kind: "title",
      id: "term-1",
      title: "vitest",
    };
    channel.onmessage?.(validEvent);
    expect(events).toEqual([validEvent]);
  });

  it("rejects malformed invoke responses at the bridge boundary", async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ id: 123, missingFields: true });
    await expect(
      terminalClient.spawn(
        { kind: "chat", id: "c-1" },
        { cols: 80, rows: 24 },
        () => {},
      ),
    ).rejects.toThrow();

    vi.mocked(invoke).mockResolvedValueOnce("not-an-array");
    await expect(terminalClient.list()).rejects.toThrow();

    vi.mocked(invoke).mockResolvedValueOnce({ default_folder: 42 });
    await expect(terminalClient.settings()).rejects.toThrow();
  });
});
