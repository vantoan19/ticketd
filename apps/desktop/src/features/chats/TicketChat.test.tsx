// @vitest-environment jsdom
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext, type LinkedRecord } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { LinkedChats } from "@/features/chats/LinkedChats";
import { createMockChatClient } from "@/features/chats/mock-client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  localStorage.clear();
});

const ticket: LinkedRecord = {
  kind: "ticket",
  id: "t1",
  reference: "T-KQ12",
  title: "Login rate limits",
  status: "Todo",
};

test.each([false, true])(
  "Chat about this ticket offers its prompt without changing a file-only draft (file attached: %s)",
  async (fileOnly) => {
    localStorage.setItem("ticketd.chat-folder", "/work/remembered");
    const client = createMockChatClient({ records: [ticket] });
    const create = vi.spyOn(client, "createChat");
    render(
      <ChatClientContext value={client}>
        <ChatProvider>
          <LinkedChats
            ticket={{ ...ticket, trashed: false }}
            folder="/work/api"
          />
          <TestReads>
            <ChatsView />
          </TestReads>
        </ChatProvider>
      </ChatClientContext>,
    );
    if (fileOnly) {
      fireEvent.change(await screen.findByLabelText("Choose files to attach"), {
        target: {
          files: [new File(["notes"], "unsent.txt", { type: "text/plain" })],
        },
      });
      await screen.findByRole("button", { name: "Remove unsent.txt" });
    }
    fireEvent.click(
      await screen.findByRole("button", { name: "Chat about this ticket" }),
    );
    const textbox = () =>
      screen.findByRole<HTMLTextAreaElement>("textbox", {
        name: "Describe a task or ask a question",
      });
    if (fileOnly) {
      expect((await textbox()).value).toBe("");
      expect(
        screen.getByRole("button", { name: "Remove unsent.txt" }),
      ).toBeTruthy();
      expect(screen.getByText(/Draft kept/)).toBeTruthy();
      fireEvent.click(
        screen.getByRole("button", { name: "Use T-KQ12 prompt" }),
      );
    }
    const box = await textbox();
    expect(box.value).toBe("Work on T-KQ12: Login rate limits");
    expect(screen.getByRole("button", { name: "Back to T-KQ12" })).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Folder: /work/api" }),
    ).toBeTruthy();
    expect(create).not.toHaveBeenCalled();

    await waitFor(() =>
      expect(
        screen.getByRole<HTMLButtonElement>("button", { name: "Start Chat" })
          .disabled,
      ).toBe(false),
    );
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(create).toHaveBeenCalled());
    expect(create.mock.calls[0]?.[0]).toMatchObject({
      folder: "/work/api",
      links: [{ kind: "ticket", id: "t1" }],
      message: "Work on T-KQ12: Login rate limits",
      ...(fileOnly && {
        attachments: [
          { name: "unsent.txt", dataUrl: "data:text/plain;base64,bm90ZXM=" },
        ],
      }),
    });
  },
);

test("a Codex Chat can find skills after its Project folder is missing", async () => {
  const client = createMockChatClient({
    harnesses: [{ id: "codex", name: "Codex", status: "ready" }],
  });
  vi.spyOn(client, "folderFiles").mockRejectedValueOnce(
    new Error("Folder is missing"),
  );
  const skills = vi
    .spyOn(client, "harnessSkills")
    .mockResolvedValue([{ name: "check-logs", description: "Inspect logs" }]);
  client.nextFolder = "/work/replacement";
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <LinkedChats
          ticket={{ ...ticket, trashed: false }}
          folder="/work/missing"
        />
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(
    await screen.findByRole("button", { name: "Chat about this ticket" }),
  );
  const scratch = await screen.findByRole("button", { name: "Scratch folder" });
  await screen.findByText(/Project folder isn’t on this computer/);
  await screen.findByRole("button", { name: /Codex.*model/i });
  const box = screen.getByLabelText("Describe a task or ask a question");
  fireEvent.change(box, { target: { value: "$ch" } });
  await waitFor(() =>
    expect(skills).toHaveBeenCalledWith("codex", null, undefined),
  );
  expect(await screen.findByText("$check-logs")).toBeTruthy();

  fireEvent.keyDown(scratch, { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Choose a folder…" }),
  );
  await screen.findByRole("button", { name: "Folder: /work/replacement" });
  fireEvent.change(box, { target: { value: "$che" } });
  await waitFor(() =>
    expect(skills).toHaveBeenCalledWith(
      "codex",
      "/work/replacement",
      undefined,
    ),
  );
  expect(await screen.findByText("$check-logs")).toBeTruthy();
  expect(
    screen.queryByText(/Project folder isn’t on this computer/),
  ).toBeNull();
  fireEvent.change(box, { target: { value: "" } });
});

test("New Chat offers the ticket's worktree first and sends its stable identity", async () => {
  const worktree = {
    id: "d9693126-37d3-4182-a02e-342677ad2863",
    project_id: "p1",
    ticket_id: ticket.id,
    branch: "search-index",
    path: "/managed/search-index-a1",
  };
  const client = {
    ...createMockChatClient({ records: [ticket] }),
    worktreeFolders: vi.fn().mockResolvedValue([
      {
        ...worktree,
        id: "unlinked",
        ticket_id: null,
        branch: "other",
        path: "/managed/other",
      },
      worktree,
    ]),
  };
  const create = vi.spyOn(client, "createChat");
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <LinkedChats
          ticket={{ ...ticket, trashed: false }}
          folder="/work/api"
        />
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Chat about this ticket" }),
  );
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Folder: /work/api" }),
    {
      key: "Enter",
    },
  );
  const option = await screen.findByRole("menuitem", {
    name: "search-index /managed/search-index-a1",
  });
  expect(screen.getByText("Linked to T-KQ12")).toBeTruthy();
  expect(screen.getAllByRole("menuitem")[0]).toBe(option);
  fireEvent.click(option);
  expect(
    screen.getByRole("button", { name: "Folder: /managed/search-index-a1" })
      .textContent,
  ).toContain("search-index");
  expect(screen.queryByRole("checkbox", { name: "New worktree" })).toBeNull();
  const send = await screen.findByRole<HTMLButtonElement>("button", {
    name: "Start Chat",
  });
  await waitFor(() => expect(send.disabled).toBe(false));
  fireEvent.click(send);
  await waitFor(() => expect(create).toHaveBeenCalled());
  expect(create.mock.calls[0]?.[0]).toMatchObject({
    folder: worktree.path,
    worktree_id: worktree.id,
  });
  expect(create.mock.calls[0]?.[0]).not.toHaveProperty("new_worktree");
});
