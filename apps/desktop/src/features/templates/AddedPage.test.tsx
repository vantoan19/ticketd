// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import { ChatClientContext } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { createMockChatClient } from "@/features/chats/mock-client";
import { NEW_CHAT } from "@/features/chats/quotes";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AddedPage } from "./AddedPage";
import type { Added } from "./added";
import { readTemplate } from "./template-file";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(() => Promise.resolve([])),
  convertFileSrc: (path: string) => path,
}));

afterEach(cleanup);

const template = readTemplate(
  JSON.stringify({
    ticketd: "template",
    format: 1,
    name: "DevOps",
    version: 1,
    author: "ticketd",
  }),
);

const added: Added = {
  id: "added",
  where: "Mori",
  project: "p-mori",
  workflows: [],
  needs: undefined,
  rows: [],
  types: [],
  taken: [],
  follows: null,
};

test("Fine-tune opens New Chat with the words and the Project, unsent", async () => {
  const user = userEvent.setup();
  const client = createMockChatClient();
  client.projectFolders.set("p-mori", "/work/mori");
  const requestChat = vi.fn();
  render(
    <TestReads>
      <ChatClientContext.Provider value={client}>
        <ChatRequestsContext.Provider
          value={{ openRequest: null, chatRequest: null, requestChat }}
        >
          <AddedPage template={template} added={added} />
        </ChatRequestsContext.Provider>
      </ChatClientContext.Provider>
    </TestReads>,
  );

  await user.click(await screen.findByRole("button", { name: "Open Chat" }));

  await waitFor(() =>
    expect(requestChat).toHaveBeenCalledWith({
      kind: "new",
      start: {
        project: { kind: "project", id: "p-mori", title: "Mori" },
        folder: "/work/mori",
      },
    }),
  );
  expect(draftOf(client, NEW_CHAT).snapshot().text).toMatch(
    /^I just added the DevOps template to Mori\. Ask me what is different/,
  );
  expect(client.created).toEqual([]);
});
