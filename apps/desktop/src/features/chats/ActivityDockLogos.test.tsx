// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { pluginFoldersClient } from "@/lib/api/plugin-folders";
import { ActivityDock } from "@/features/chats/ActivityDock";
import {
  ChatClientContext,
  type TranscriptItem,
} from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { QuestionDrafts } from "@/features/chats/question-drafts";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const logo = { light: "data:image/svg+xml;base64,TElHSFQ=", dark: null };

const approval = (
  connector: string,
): Extract<TranscriptItem, { kind: "request" }> => ({
  id: "change-1",
  at: "2027-01-01T10:00:00Z",
  kind: "request",
  request: "approval",
  title: "An agent in this Chat wants to update a record in Print Shop",
  options: [
    { id: "allow", label: "Allow once" },
    { id: "deny", label: "Decline" },
  ],
  free_text: false,
  state: "pending",
  connector_approval: {
    connector,
    service: "Print Shop",
    place: "Order 12",
    before: null,
    preview: { kind: "delete" },
    exact: "{}",
  },
});

const dock = (request: TranscriptItem & { kind: "request" }) =>
  render(
    <ChatClientContext value={createMockChatClient()}>
      <ActivityDock
        chat={chatState({ id: "c1", title: "Demo Chat", activity: "waiting" })}
        requests={[request]}
        onAnswer={async () => {}}
        questionDrafts={new QuestionDrafts()}
        onLeave={() => {}}
      />
    </ChatClientContext>,
    { wrapper: TestReads },
  );

test("a pending approval from a plugin connector shows the plugin's image in the main Chat", async () => {
  const list = vi.spyOn(pluginFoldersClient, "list").mockResolvedValue([
    {
      connectors: {
        shop: { id: "plugin:print-shop:shop", name: "Print Shop" },
      },
      logos: { plugin: logo, servers: {} },
    },
  ] as never);
  dock(approval("plugin:print-shop:shop"));
  const heading = screen.getByRole("heading", { name: /Print Shop$/ });
  await waitFor(() =>
    expect(heading.querySelector("svg > image")?.getAttribute("href")).toBe(
      logo.light,
    ),
  );
  expect(list).toHaveBeenCalledOnce();
});

test("a built-in connector's approval asks for no plugin list", () => {
  const list = vi.spyOn(pluginFoldersClient, "list");
  dock(approval("notion"));
  expect(screen.getByRole("heading", { name: /Print Shop$/ })).toBeTruthy();
  expect(list).not.toHaveBeenCalled();
});
