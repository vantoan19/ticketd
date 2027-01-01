// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  cleanup,
  render,
  renderHook,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext } from "@/features/chats/client-core";
import type { ChatClient } from "@/features/chats/client";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";
import { TestReads } from "@/lib/workspace-reads/testing";
import { NewDesignHold } from "./NewDesignHold";
import { NewDesignStage } from "./NewDesignStage";
import { newDesignTarget, useNewDesignClosed } from "./new-design-tab";

afterEach(() => {
  cleanup();
  clearMocks();
});

const started = {
  title: null,
  attempt_id: null,
  artifact_id: null,
  screens: 0,
  stopped: false,
};

test("A New Design is an empty canvas until a screen is handed over", async () => {
  mockIPC((command) => (command === "design_new" ? started : null));
  render(
    <TestReads>
      <NewDesignStage
        chatId="chat-1"
        onTitle={() => {}}
        onSaved={() => {}}
        onDiscarded={() => {}}
      />
    </TestReads>,
  );
  expect(
    await screen.findByText("Your screens will appear here"),
  ).toBeTruthy();
});

test("The saved Design takes the tab over with the name the Agent gave it", async () => {
  mockIPC((command) =>
    command === "design_new"
      ? { ...started, title: "Gift cards", artifact_id: "art-1" }
      : null,
  );
  const saved = vi.fn();
  const named = vi.fn();
  render(
    <TestReads>
      <NewDesignStage
        chatId="chat-1"
        onTitle={named}
        onSaved={saved}
        onDiscarded={() => {}}
      />
    </TestReads>,
  );
  await waitFor(() =>
    expect(saved).toHaveBeenCalledWith("art-1", "Gift cards"),
  );
  expect(named).toHaveBeenCalledWith("Gift cards");
});

test("A New Design stopped after its first screens goes on with Continue", async () => {
  mockIPC((command) =>
    command === "design_new"
      ? { ...started, attempt_id: "try-1", screens: 2, stopped: true }
      : null,
  );
  const send = vi.fn(async () => {});
  render(
    <TestReads>
      <ChatClientContext value={{ send } as unknown as ChatClient}>
        <NewDesignHold chatId="chat-1" />
      </ChatClientContext>
    </TestReads>,
  );
  expect(await screen.findByText("Stopped after 2 screens")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Continue" }));
  expect(send).toHaveBeenCalledWith(
    "chat-1",
    "Continue with the remaining screens.",
  );
});

test.each([
  [true, 1],
  [false, 0],
])(
  "Closing the tab says no Artifact was created only when nothing was made (%s)",
  async (nothing, said) => {
    const closed: unknown[] = [];
    mockIPC((command, args) => {
      if (command !== "design_new_close") return null;
      closed.push(args);
      return nothing;
    });
    const store = createOwnerTabsRegistry().forOwner({
      kind: "chat",
      id: "chat-1",
    });
    const key = store.open(newDesignTarget("chat-1"), { keep: true });
    const onNothingMade = vi.fn();
    renderHook(() => useNewDesignClosed(store, onNothingMade));
    store.close(key);
    await waitFor(() => expect(closed).toEqual([{ chatId: "chat-1" }]));
    await waitFor(() => expect(onNothingMade).toHaveBeenCalledTimes(said));
  },
);
