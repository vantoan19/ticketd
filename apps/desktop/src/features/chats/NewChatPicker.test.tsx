// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ChatClientContext, type ChatClient } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { NewChat } from "@/features/chats/NewChat";
import { TestReads } from "@/lib/workspace-reads/testing";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

beforeEach(() => localStorage.clear());
afterEach(() => cleanup());

function renderNewChat(client: ChatClient) {
  return render(
    <ChatClientContext value={client}>
      <TestReads>
        <NewChat
          expanded={false}
          single={false}
          onExpand={() => {}}
          onReturn={() => {}}
          onClose={() => {}}
          onCreated={() => {}}
        />
      </TestReads>
    </ChatClientContext>,
  );
}

test("opening Usage on Claude Code does not track inactive Codex accounts", async () => {
  const trackCodexAccounts = vi.fn(async () => []);
  const base = createMockChatClient();
  const client: ChatClient = {
    ...base,
    harnesses: async () => [
      {
        id: "claude-code",
        name: "Claude Code",
        status: "ready",
        usable: true,
        supports_usage: true,
      },
      {
        id: "codex",
        name: "Codex",
        status: "ready",
        usable: true,
        supports_usage: true,
      },
    ],
    codexAccounts: async () => [
      { id: "acct-work", name: "Work" },
      { id: "acct-personal", name: "Personal" },
    ],
    codexDefaultAccount: async () => null,
    trackCodexAccounts,
  };

  renderNewChat(client);
  const trigger = await screen.findByRole("button", {
    name: /^Claude Code/,
  });
  fireEvent.click(trigger);
  fireEvent.click(await screen.findByRole("button", { name: "Usage" }));
  expect(
    await screen.findByRole("dialog", { name: "Claude Code usage" }),
  ).toBeTruthy();
  expect(trackCodexAccounts).not.toHaveBeenCalled();
});

test("cross-harness search uses the default named Codex account catalog when another harness is active", async () => {
  const workId = "acct-work-id";
  const base = createMockChatClient();
  const claudeStatus = {
    id: "claude-code",
    name: "Claude Code",
    status: "ready" as const,
    usable: true,
    supports_usage: true,
  };
  const codexStatus = {
    id: "codex",
    name: "Codex",
    status: "ready" as const,
    usable: true,
    supports_usage: true,
  };
  const client: ChatClient = {
    ...base,
    harnesses: async () => [claudeStatus, codexStatus],
    onHarnessSnapshot: () => () => {},
    harnessSnapshots: async () => [
      {
        seq: 1,
        target_seq: 1,
        harness_id: "claude-code",
        status: claudeStatus,
        usage: null,
        catalog: {
          options: {
            harness_id: "claude-code",
            models: [
              {
                id: "opus",
                label: "Opus 5.6",
                is_default: true,
                allowed: true,
                efforts: [],
              },
            ],
          },
          error: null,
          stale: false,
          version: null,
        },
        paused: false,
        removed: false,
      },
      {
        seq: 1,
        target_seq: 1,
        harness_id: "codex",
        status: codexStatus,
        usage: null,
        catalog: {
          options: {
            harness_id: "codex",
            models: [
              {
                id: "system-only",
                label: "System Only Model",
                is_default: true,
                allowed: true,
                efforts: [],
              },
            ],
          },
          error: null,
          stale: false,
          version: null,
        },
        paused: false,
        removed: false,
      },
      {
        seq: 1,
        target_seq: 1,
        harness_id: "codex",
        account_id: workId,
        status: { ...codexStatus, account_id: workId },
        usage: null,
        catalog: {
          options: {
            harness_id: "codex",
            models: [
              {
                id: "work-model",
                label: "Work Account Model",
                is_default: true,
                allowed: true,
                efforts: [],
              },
            ],
          },
          error: null,
          stale: false,
          version: null,
        },
        paused: false,
        removed: false,
      },
    ],
    codexAccounts: async () => [{ id: workId, name: "Work" }],
    codexDefaultAccount: async () => workId,
    trackCodexAccounts: async () => [
      {
        harness_id: "codex",
        account_id: workId,
        status: { ...codexStatus, account_id: workId },
        removed: false,
      },
    ],
  };

  renderNewChat(client);
  fireEvent.click(await screen.findByRole("button", { name: /^Claude Code/ }));
  const search = await screen.findByRole("textbox", { name: "Search models" });
  fireEvent.change(search, { target: { value: "model" } });

  await waitFor(() =>
    expect(
      screen.getByRole("radio", { name: /Work Account Model/ }),
    ).toBeTruthy(),
  );
  expect(screen.queryByRole("radio", { name: /System Only Model/ })).toBeNull();
});

test("cold-paint stale snapshot renders cached model and effort immediately while Send stays disabled", async () => {
  localStorage.setItem("ticketd.chat-harness", "antigravity");
  const base = createMockChatClient();
  let resolveHarnesses!: (
    value: Awaited<ReturnType<ChatClient["harnesses"]>>,
  ) => void;
  const harnessesPending = new Promise<
    Awaited<ReturnType<ChatClient["harnesses"]>>
  >((resolve) => {
    resolveHarnesses = resolve;
  });
  const client: ChatClient = {
    ...base,
    harnesses: () => harnessesPending,
    harnessSnapshots: async () => [
      {
        seq: 1,
        target_seq: 1,
        harness_id: "antigravity",
        status: null,
        usage_generation: 0,
        usage: null,
        catalog: {
          options: {
            harness_id: "antigravity",
            models: [
              {
                id: "gemini-3",
                label: "Gemini 3",
                is_default: true,
                allowed: true,
                efforts: [
                  {
                    id: "medium",
                    label: "Medium",
                    is_default: true,
                    allowed: true,
                  },
                  {
                    id: "high",
                    label: "High",
                    is_default: false,
                    allowed: true,
                  },
                ],
              },
            ],
          },
          error: null,
          stale: true,
          version: "1.6",
        },
        paused: false,
        removed: false,
      },
    ],
    harnessOptions: async () => ({
      harness_id: "antigravity",
      models: [
        {
          id: "gemini-3",
          label: "Gemini 3",
          is_default: true,
          allowed: true,
          efforts: [
            { id: "medium", label: "Medium", is_default: true, allowed: true },
          ],
        },
      ],
    }),
  };

  renderNewChat(client);
  const trigger = await screen.findByRole("button", {
    name: /Antigravity, model Gemini 3, effort Medium/,
  });
  expect(screen.queryByText("Checking harnesses…")).toBeNull();

  const input = screen.getByRole("textbox", {
    name: "Describe a task or ask a question",
  });
  fireEvent.change(input, { target: { value: "Hello" } });
  expect(
    screen.getByRole("button", { name: "Start Chat" }).hasAttribute("disabled"),
  ).toBe(true);

  fireEvent.click(trigger);
  expect(
    await screen.findByText("Confirming models… cached snapshot ready"),
  ).toBeTruthy();
  expect(screen.getByText("v1.6")).toBeTruthy();
  expect(screen.getByRole("radio", { name: /Gemini 3/ })).toBeTruthy();
  expect(screen.getByRole("slider", { name: "Effort" })).toBeTruthy();

  resolveHarnesses([
    {
      id: "antigravity",
      name: "Antigravity",
      status: "ready",
      usable: true,
      supports_usage: true,
    },
  ]);
  await waitFor(() =>
    expect(
      screen
        .getByRole("button", { name: "Start Chat" })
        .hasAttribute("disabled"),
    ).toBe(false),
  );
});

test("cold-paint with multiple stale snapshots honors the remembered harness", async () => {
  localStorage.setItem("ticketd.chat-harness", "antigravity");
  const base = createMockChatClient();
  const pendingHarnesses = new Promise<
    Awaited<ReturnType<ChatClient["harnesses"]>>
  >(() => {});
  const client: ChatClient = {
    ...base,
    harnesses: () => pendingHarnesses,
    harnessSnapshots: async () => [
      {
        seq: 1,
        target_seq: 1,
        harness_id: "claude-code",
        status: null,
        usage_generation: 0,
        usage: null,
        catalog: {
          options: {
            harness_id: "claude-code",
            models: [
              {
                id: "opus",
                label: "Opus 5.5",
                is_default: true,
                allowed: true,
                efforts: [],
              },
            ],
          },
          error: null,
          stale: true,
          version: "2.1",
        },
        paused: false,
        removed: false,
      },
      {
        seq: 2,
        target_seq: 1,
        harness_id: "antigravity",
        status: null,
        usage_generation: 0,
        usage: null,
        catalog: {
          options: {
            harness_id: "antigravity",
            models: [
              {
                id: "gemini-3",
                label: "Gemini 3",
                is_default: true,
                allowed: true,
                efforts: [],
              },
            ],
          },
          error: null,
          stale: true,
          version: "1.6",
        },
        paused: false,
        removed: false,
      },
    ],
  };

  renderNewChat(client);
  expect(
    await screen.findByRole("button", { name: /Antigravity, model Gemini 3/ }),
  ).toBeTruthy();
});

test("Refresh models forces harnessOptions on a healthy non-stale catalog", async () => {
  const base = createMockChatClient();
  const harnessOptions = vi.fn(async () => ({
    harness_id: "antigravity",
    models: [
      {
        id: "gemini-3",
        label: "Gemini 3",
        is_default: true,
        allowed: true,
        efforts: [],
      },
    ],
  }));
  const client: ChatClient = {
    ...base,
    harnesses: async () => [
      {
        id: "antigravity",
        name: "Antigravity",
        status: "ready",
        usable: true,
        supports_usage: true,
      },
    ],
    harnessOptions,
  };

  renderNewChat(client);
  const trigger = await screen.findByRole("button", {
    name: /Antigravity, model Gemini 3/,
  });
  await waitFor(() => expect(harnessOptions).toHaveBeenCalledTimes(1));

  fireEvent.click(trigger);
  fireEvent.click(
    await screen.findByRole("button", { name: "Refresh models" }),
  );
  await waitFor(() =>
    expect(harnessOptions).toHaveBeenCalledWith("antigravity", undefined, true),
  );
});
