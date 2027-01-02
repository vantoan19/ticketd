import { describe, expect, it, vi } from "vitest";
import {
  ChatError,
  unavailableChatClient,
  type ChatChange,
} from "@/features/chats/client";
import {
  createHostChatClient,
  type HostBridge,
} from "@/features/chats/host-client";
import { ticketAgentFixtures } from "@/features/chats/ticket-agent-fixtures";
import { describeFailure } from "@/lib/api/describe-failure";
import { deferred } from "@/lib/workspace-reads/test-support";

const chat = {
  id: "c1",
  title: "Plan the release",
  harness: { id: "codex", name: "Codex" },
  folder: {
    path: "/work/app",
    name: "app",
    managed: false,
    missing: false,
    shared_with: [],
  },
  retention: "active",
  activity: "working",
  steering: { available: false },
  links: [],
  queue: [],
  queue_paused: false,
  unseen: false,
  muted: false,
  has_composer: true,
};
const response = (text: string) => ({
  id: "m1",
  at: "",
  kind: "response",
  text,
  state: "streaming",
});

/** A backend that answers from a table and lets the test push feed messages and events. */
function stubBridge(replies: Record<string, unknown> = {}) {
  const channels: ((message: unknown) => void)[] = [];
  const events = new Map<string, (payload: unknown) => void>();
  const invoke = vi.fn(async (command: string) => {
    const reply = replies[command];
    if (
      reply instanceof Error ||
      (reply && typeof reply === "object" && "code" in reply)
    )
      throw reply;
    return reply;
  });
  const bridge: HostBridge = {
    invoke,
    listen: async (event, handler) => {
      events.set(event, handler);
      return () => events.delete(event);
    },
    channel: (onMessage) => channels.push(onMessage),
    pickFolder: async () => null,
    saveFile: async () => null,
  };
  return {
    bridge,
    invoke,
    events,
    /** Sends on the feed of the nth `chat_open`. */
    push: (message: unknown, feed = 0) => channels[feed]?.(message),
  };
}

const opened = (subscription = 7) => ({
  chat_open: { subscription, snapshot: { chat, items: [], cursor: 0 } },
});

describe("the desktop Chat client", () => {
  it("targets restoration to the saved Chat and accepts an update-required sign-in response", async () => {
    const account = "8a816453-4463-48ae-83da-3d2c52234f4a";
    const { bridge, invoke } = stubBridge({ codex_sign_in: "update_required" });
    const client = createHostChatClient(bridge);
    expect(
      await client.signInToCodex(
        "attempt",
        () => {},
        undefined,
        account,
        "restored-chat",
      ),
    ).toBe("update_required");
    expect(invoke).toHaveBeenLastCalledWith(
      "codex_sign_in",
      expect.objectContaining({
        accountId: account,
        restoreChatId: "restored-chat",
      }),
    );
    await client.signInToCodex("retry", () => {}, undefined, account);
    expect(invoke).toHaveBeenLastCalledWith("codex_sign_in", {
      attempt: "retry",
      progress: expect.anything(),
      accountId: account,
    });
  });

  it("reports when Codex could not clear a rejected sign-in", async () => {
    const { bridge } = stubBridge({ codex_sign_in: "cleanup_failed" });
    expect(
      await createHostChatClient(bridge).signInToCodex("retry", () => {}),
    ).toBe("cleanup_failed");
  });

  it("retries pending credential cleanup without requesting removal", async () => {
    const account = "8a816453-4463-48ae-83da-3d2c52234f4a";
    const { bridge, invoke } = stubBridge({ codex_pending_cleanup: [account] });
    const client = createHostChatClient(bridge);
    expect(await client.pendingCodexCleanup?.()).toEqual([account]);
    await client.retryCodexCleanup(account);
    expect(invoke).toHaveBeenLastCalledWith("codex_retry_cleanup", {
      accountId: account,
    });
  });

  it("reads attachment previews through their scoped metadata and binary paths", async () => {
    const bytes = new Uint8Array([37, 80, 68, 70, 45, 255]);
    const pdf = stubBridge({
      chat_attachment_preview: { kind: "pdf" },
      chat_attachment_pdf: bytes.buffer,
    });
    expect(
      await createHostChatClient(pdf.bridge).attachmentPreview("c1", "pdf1"),
    ).toEqual({ kind: "pdf", bytes });
    expect(pdf.invoke.mock.calls).toEqual([
      ["chat_attachment_preview", { chatId: "c1", attachmentId: "pdf1" }],
      ["chat_attachment_pdf", { chatId: "c1", attachmentId: "pdf1" }],
    ]);

    const text = stubBridge({
      chat_attachment_preview: { kind: "text", text: "Saved notes" },
    });
    expect(
      await createHostChatClient(text.bridge).attachmentPreview("c1", "text1"),
    ).toEqual({ kind: "text", text: "Saved notes" });
    expect(text.invoke).toHaveBeenCalledTimes(1);
  });

  it("opens and releases a recording using its receipt and rejects remote URLs", async () => {
    const url = "http://127.0.0.1:4567/recording/" + "a".repeat(32);
    const stub = stubBridge({
      chat_open_recording: url,
      chat_close_recording: null,
    });
    const client = createHostChatClient(stub.bridge);
    expect(await client.openRecording("c1", "r1")).toBe(url);
    await client.closeRecording("r1");
    expect(stub.invoke.mock.calls).toEqual([
      ["chat_open_recording", { chatId: "c1", recordingId: "r1" }],
      ["chat_close_recording", { recordingId: "r1" }],
    ]);
    const remote = stubBridge({
      chat_open_recording: url.replace("127.0.0.1", "example.org"),
    });
    await expect(
      createHostChatClient(remote.bridge).openRecording("c1", "r1"),
    ).rejects.toThrow();
  });

  it("reads a local image and a Step diff through the Chat's scoped commands", async () => {
    const image = "data:image/png;base64,aW1hZ2U=";
    const diff = {
      path: "src/app.ts",
      binary: false,
      hunks: [
        {
          old_start: 1,
          old_count: 1,
          new_start: 1,
          new_count: 1,
          lines: [
            { kind: "remove", text: "old" },
            { kind: "add", text: "new" },
          ],
        },
      ],
    };
    const stub = stubBridge({
      chat_read_local_image: image,
      chat_file_diff: diff,
    });
    const client = createHostChatClient(stub.bridge);
    expect(await client.readLocalImage("c1", "diagram.png")).toBe(image);
    expect(await client.fileDiff("c1", "src/app.ts", "step-1")).toEqual(diff);
    expect(stub.invoke.mock.calls).toEqual([
      ["chat_read_local_image", { chatId: "c1", path: "diagram.png" }],
      [
        "chat_file_diff",
        { chatId: "c1", path: "src/app.ts", toolId: "step-1" },
      ],
    ]);
  });

  it("rejects an unrecognized image URL or malformed diff from the host", async () => {
    const stub = stubBridge({
      chat_read_local_image: "https://example.test/diagram.png",
      chat_file_diff: { path: "src/app.ts", binary: false, hunks: ["bad"] },
    });
    const client = createHostChatClient(stub.bridge);
    await expect(client.readLocalImage("c1", "diagram.png")).rejects.toThrow();
    await expect(client.fileDiff("c1", "src/app.ts")).rejects.toThrow();
  });

  it("reads ticket work from the initial Chat overview and its updates", async () => {
    const counts = { needs_you: 0, unread: 0, app_icon: 0, working: 1 };
    const agents = ticketAgentFixtures().subAgent;
    const overview = { ...counts, ticket_agents: [["ticket-a", agents]] };
    const stub = stubBridge({ chat_overview: overview });
    const client = createHostChatClient(stub.bridge);
    expect(await client.overview()).toEqual(overview);

    const seen = vi.fn();
    const stop = client.subscribeOverview(seen);
    await Promise.resolve();
    const moved = { ...counts, ticket_agents: [["ticket-b", agents]] };
    stub.events.get("chat-overview")?.(moved);
    expect(seen).toHaveBeenCalledWith(moved);
    expect(stub.invoke).toHaveBeenCalledTimes(1);
    stop();
  });

  it("sends the Chat identity and explicit title to the desktop", async () => {
    const stub = stubBridge();
    await createHostChatClient(stub.bridge).rename(
      "c1",
      "Export retry handling",
    );
    expect(stub.invoke).toHaveBeenCalledWith("chat_rename", {
      chatId: "c1",
      title: "Export retry handling",
    });
  });

  it("offers registered checkouts of active Projects", async () => {
    const stub = stubBridge({
      list_projects: [
        {
          id: "p1",
          name: "Storefront",
          path: "/work/storefront",
          paths: ["/work/storefront", "/worktrees/storefront"],
        },
        { id: "p2", name: "On another computer", path: "", paths: [] },
        {
          id: "p3",
          name: "Archived Project",
          path: "/old",
          paths: ["/old"],
          archived: true,
        },
      ],
    });
    const client = createHostChatClient(stub.bridge);

    expect(await client.listProjectFolders()).toEqual([
      {
        project: { id: "p1", title: "Storefront" },
        path: "/work/storefront",
      },
      {
        project: { id: "p1", title: "Storefront" },
        path: "/worktrees/storefront",
      },
    ]);
  });

  it("delivers changes that arrived before the view subscribed, in order", async () => {
    const stub = stubBridge(opened());
    const client = createHostChatClient(stub.bridge);
    const snapshot = await client.openChat("c1");
    stub.push({ seq: 1, kind: "item", item: response("Hel") });
    const seen: ChatChange[] = [];

    const stop = client.subscribe("c1", snapshot.cursor, (c) => seen.push(c));
    stub.push({ seq: 2, kind: "text", item_id: "m1", text: "lo" });

    expect(seen.map((change) => change.seq)).toEqual([1, 2]);
    stop();
    expect(stub.invoke).toHaveBeenLastCalledWith("chat_close", {
      subscription: 7,
    });
    stub.push({ seq: 3, kind: "text", item_id: "m1", text: "!" });
    expect(seen).toHaveLength(2);
  });

  it("passes on an update's changes, sent together, one by one in order", async () => {
    const stub = stubBridge(opened());
    const client = createHostChatClient(stub.bridge);
    const snapshot = await client.openChat("c1");
    stub.push([{ seq: 1, kind: "item", item: response("Hel") }]);
    const seen: ChatChange[] = [];
    client.subscribe("c1", snapshot.cursor, (change) => seen.push(change));

    stub.push([
      { seq: 2, kind: "text", item_id: "m1", text: "lo" },
      { seq: 3, kind: "chat", chat },
    ]);

    expect(seen.map((change) => [change.seq, change.kind])).toEqual([
      [1, "item"],
      [2, "text"],
      [3, "chat"],
    ]);
  });

  it("turns a change it cannot read into a resync instead of passing it on", async () => {
    const stub = stubBridge(opened());
    const client = createHostChatClient(stub.bridge);
    const snapshot = await client.openChat("c1");
    const seen: ChatChange[] = [];
    client.subscribe("c1", snapshot.cursor, (change) => seen.push(change));
    stub.push({ seq: 1, kind: "item", item: response("Hi") });

    stub.push({ seq: 2, kind: "item", item: { kind: "codex/agentMessage" } });
    stub.push({ seq: 3, kind: "text", item_id: "m1", text: "late" });

    expect(seen.map((change) => [change.seq, change.kind])).toEqual([
      [1, "item"],
      [2, "resync"],
    ]);
    expect(stub.invoke).toHaveBeenLastCalledWith("chat_close", {
      subscription: 7,
    });
  });

  it("tells a subscriber with no feed behind its snapshot to open the Chat again", async () => {
    const client = createHostChatClient(stubBridge().bridge);
    const seen: ChatChange[] = [];

    client.subscribe("c1", 4, (change) => seen.push(change));
    await Promise.resolve();

    expect(seen).toEqual([{ seq: 5, kind: "resync" }]);
  });

  it("abandons an open nobody subscribed to when the Chat is opened again", async () => {
    const stub = stubBridge(opened());
    const client = createHostChatClient(stub.bridge);
    await client.openChat("c1");

    const snapshot = await client.openChat("c1");
    const seen: ChatChange[] = [];
    client.subscribe("c1", snapshot.cursor, (change) => seen.push(change));
    stub.push({ seq: 1, kind: "item", item: response("old") }, 0);
    stub.push({ seq: 1, kind: "item", item: response("new") }, 1);

    expect(stub.invoke).toHaveBeenCalledWith("chat_close", { subscription: 7 });
    expect(seen).toHaveLength(1);
  });

  it("closes a late canceled open without displacing other views with the same cursor", async () => {
    const stub = stubBridge();
    const lateReply = deferred<unknown>();
    stub.invoke
      .mockImplementationOnce(() => lateReply.promise)
      .mockResolvedValueOnce(opened(8).chat_open)
      .mockResolvedValueOnce(opened(9).chat_open);
    const client = createHostChatClient(stub.bridge);
    const abandoned = new AbortController();
    const ticket = new AbortController();
    const detail = new AbortController();
    const late = client.openChat("c1", abandoned.signal);
    abandoned.abort();
    const ticketRead = await client.openChat("c1", ticket.signal);
    const detailRead = await client.openChat("c1", detail.signal);
    lateReply.resolve(opened(7).chat_open);
    await late;

    const ticketChanged = vi.fn();
    const detailChanged = vi.fn();
    client.subscribe("c1", ticketRead.cursor, ticketChanged, ticket.signal);
    client.subscribe("c1", detailRead.cursor, detailChanged, detail.signal);
    const ticketChange = { seq: 1, kind: "item", item: response("ticket") };
    const detailChange = { seq: 1, kind: "item", item: response("detail") };
    stub.push(ticketChange, 1);
    stub.push(detailChange, 2);
    expect(ticketChanged).toHaveBeenCalledExactlyOnceWith(ticketChange);
    expect(detailChanged).toHaveBeenCalledExactlyOnceWith(detailChange);
    expect(
      stub.invoke.mock.calls.filter(([command]) => command === "chat_close"),
    ).toEqual([["chat_close", { subscription: 7 }]]);

    ticket.abort();
    stub.push({ seq: 2, kind: "text", item_id: "m1", text: " later" }, 1);
    stub.push({ seq: 2, kind: "text", item_id: "m1", text: " later" }, 2);
    expect(ticketChanged).toHaveBeenCalledTimes(1);
    expect(detailChanged).toHaveBeenCalledTimes(2);
    expect(stub.invoke).toHaveBeenLastCalledWith("chat_close", {
      subscription: 8,
    });
    detail.abort();
  });

  it("rejects backend values that do not match the contract", async () => {
    const stub = stubBridge({
      chat_list: [{ id: "c1", title: "No activity field" }],
      chat_open: {
        subscription: 1,
        snapshot: { chat, items: [{}], cursor: 0 },
      },
      chat_overview: { needs_you: -1, unread: 0, app_icon: 0, working: 0 },
    });
    const client = createHostChatClient(stub.bridge);

    await expect(client.listChats("active")).rejects.toThrow();
    await expect(client.openChat("c1")).rejects.toThrow();
    await expect(client.overview()).rejects.toThrow();
  });

  it("reports a refused command by its code and the backend's own words", async () => {
    const stub = stubBridge({
      chat_answer: {
        code: "stale",
        message: "this request is no longer waiting for an answer",
      },
      chat_stop: new Error("the workspace is locked"),
    });
    const client = createHostChatClient(stub.bridge);

    const stale = client.answer("c1", "r1", { option_id: "allow" });
    await expect(stale).rejects.toEqual(
      new ChatError("stale", "this request is no longer waiting for an answer"),
    );
    await expect(stale).rejects.toHaveProperty("code", "stale");
    await expect(client.stop("c1")).rejects.toHaveProperty("code", "failed");
    expect(stub.invoke).toHaveBeenCalledWith("chat_answer", {
      chatId: "c1",
      requestId: "r1",
      answer: { option_id: "allow" },
    });
  });

  it("keeps a busy Workspace recognizable as a retryable Chat send failure", async () => {
    const stub = stubBridge({
      chat_send: { code: "workspace_locked", message: "database is locked" },
    });
    const client = createHostChatClient(stub.bridge);

    await expect(client.send("c1", "Second message")).rejects.toEqual(
      new ChatError("workspace_locked", "database is locked"),
    );
  });

  it("does not offer retry for an unrecognized Chat host failure", async () => {
    const stub = stubBridge({
      chat_send: { code: "new_failure", message: "host diagnostics" },
    });
    const client = createHostChatClient(stub.bridge);

    await expect(
      client
        .send("c1", "Second message")
        .catch((reason: unknown) =>
          describeFailure(reason, "send the message"),
        ),
    ).resolves.toMatchObject({ action: null, details: "host diagnostics" });
  });

  it("keeps the backend's words when a background task Stop is not confirmed", async () => {
    const stub = stubBridge({
      chat_stop_background_task: {
        code: "unconfirmed",
        message: "the harness did not confirm the stop",
      },
    });
    const client = createHostChatClient(stub.bridge);

    await expect(client.stopBackgroundTask("c1", "t1")).rejects.toEqual(
      new ChatError("unconfirmed", "the harness did not confirm the stop"),
    );
  });

  it("stops one sub-agent through its own command, and reports a refusal in the backend's words", async () => {
    const stub = stubBridge({
      chat_stop_sub_agent: {
        code: "stale",
        message: "that sub-agent is no longer running",
      },
    });
    const client = createHostChatClient(stub.bridge);

    await expect(client.stopSubAgent("c1", "sa-bypass")).rejects.toEqual(
      new ChatError("stale", "that sub-agent is no longer running"),
    );
    expect(stub.invoke).toHaveBeenCalledWith("chat_stop_sub_agent", {
      chatId: "c1",
      subAgent: "sa-bypass",
    });
  });

  it("routes direct input through the sub-agent command and keeps the harness refusal", async () => {
    const stub = stubBridge({
      chat_send_sub_agent: {
        code: "failed",
        message: "The harness refused this message.",
      },
    });
    const client = createHostChatClient(stub.bridge);

    await expect(
      client.sendSubAgent("c1", "sa-bypass", "Check again"),
    ).rejects.toEqual(
      new ChatError("failed", "The harness refused this message."),
    );
    expect(stub.invoke).toHaveBeenCalledWith("chat_send_sub_agent", {
      chatId: "c1",
      subAgent: "sa-bypass",
      text: "Check again",
    });
  });

  it("passes on overview and quit events only when they are well formed", async () => {
    const stub = stubBridge();
    const client = createHostChatClient(stub.bridge);
    const overviews: unknown[] = [];
    const quits: unknown[] = [];
    const stop = client.subscribeOverview((value) => overviews.push(value));
    client.onQuitRequested((stopping) => quits.push(stopping));
    await Promise.resolve();

    const counts = { needs_you: 1, unread: 0, app_icon: 1, working: 2 };
    stub.events.get("chat-overview")?.(counts);
    stub.events.get("chat-overview")?.({ needs_you: "many" });
    stub.events.get("chat-quit-requested")?.({ chats: 2, runs: 1 });
    stub.events.get("chat-quit-requested")?.(2);
    stop();
    await Promise.resolve();

    expect(overviews).toEqual([counts]);
    expect(quits).toEqual([{ chats: 2, runs: 1 }]);
    expect(stub.events.has("chat-overview")).toBe(false);
  });

  it("opens the Chat a failed first send left behind instead of losing it", async () => {
    const input = {
      command_id: "0b9a1c4e-0000-4000-8000-000000000001",
      harness_id: "codex",
      folder: null,
      links: [{ kind: "project" as const, id: "p1" }],
      message: "first",
    };
    const created = { chat_id: "c1", send_error: "storage failed" };
    const client = createHostChatClient(
      stubBridge({ chat_create: created }).bridge,
    );
    expect(await client.createChat(input)).toEqual(created);

    const old = createHostChatClient(stubBridge({ chat_create: "c1" }).bridge);
    await expect(old.createChat(input)).rejects.toThrow();
  });

  it("preserves the checkout in a saved worktree Chat's launch failure", async () => {
    const client = createHostChatClient(
      stubBridge({
        chat_create: {
          code: "failed",
          message: "The agent couldn’t start.",
          prepared_worktree: {
            id: "0b9a1c4e-0000-4000-8000-000000000001",
            path: "/worktrees/index-recovery",
          },
        },
      }).bridge,
    );
    await expect(
      client.createChat({
        command_id: "0b9a1c4e-0000-4000-8000-000000000001",
        harness_id: "codex",
        folder: "/workspace/project",
        links: [],
        message: "first",
        new_worktree: {
          base_ref: "refs/heads/main",
          branch: "ticketd/recover",
        },
      }),
    ).rejects.toMatchObject({
      code: "failed",
      preparedWorktree: {
        id: "0b9a1c4e-0000-4000-8000-000000000001",
        path: "/worktrees/index-recovery",
      },
    });
  });

  it("CH-47: finds a typed reference's ticket first, once, and never a trashed one", async () => {
    const fv1 = {
      kind: "ticket",
      id: "t1",
      reference: "T-FV1",
      title: "Board columns",
      status: "Todo",
    };
    const other = { kind: "document", id: "d1", title: "T-FV1 notes" };
    // What show_ticket replies, trimmed to what a link needs.
    const ticket = {
      id: "t1",
      reference: "T-FV1",
      title: "Board columns",
      status: "Todo",
      trashed: false,
    };
    const stub = stubBridge({
      chat_search_records: [other, fv1],
      show_ticket: ticket,
    });
    const client = createHostChatClient(stub.bridge);
    expect(await client.searchRecords(" t-fv1 ")).toEqual([fv1, other]);
    expect(stub.invoke).toHaveBeenCalledWith("show_ticket", {
      reference: "T-FV1",
    });

    const trashed = stubBridge({
      chat_search_records: [],
      show_ticket: { ...ticket, trashed: true },
    });
    expect(
      await createHostChatClient(trashed.bridge).searchRecords("T-FV1"),
    ).toEqual([]);

    // Not a reference: no lookup; an unknown reference is no failure.
    const plain = stubBridge({ chat_search_records: [] });
    await createHostChatClient(plain.bridge).searchRecords("board");
    expect(plain.invoke).not.toHaveBeenCalledWith(
      "show_ticket",
      expect.anything(),
    );
    const missing = stubBridge({
      chat_search_records: [],
      show_ticket: new Error("No ticket T-ZZ9"),
    });
    expect(
      await createHostChatClient(missing.bridge).searchRecords("T-ZZ9"),
    ).toEqual([]);
  });

  it("stops a background task and reads its log through their own commands", async () => {
    const stub = stubBridge({
      chat_stop_background_task: null,
      chat_background_task_output: {
        text: "ok\n",
        offset: 0,
        next_offset: 3,
        size: 3,
        truncated: false,
        complete: true,
      },
    });
    const client = createHostChatClient(stub.bridge);

    await client.stopBackgroundTask("c1", "bt-1");
    expect(stub.invoke).toHaveBeenCalledWith("chat_stop_background_task", {
      chatId: "c1",
      taskId: "bt-1",
    });
    await expect(client.backgroundTaskOutput("c1", "bt-1")).resolves.toEqual({
      text: "ok\n",
      offset: 0,
      next_offset: 3,
      size: 3,
      truncated: false,
      complete: true,
    });
    expect(stub.invoke).toHaveBeenLastCalledWith(
      "chat_background_task_output",
      {
        chatId: "c1",
        taskId: "bt-1",
        offset: null,
      },
    );
  });

  it("reads Git telemetry, runs user-confirmed commit, and opens PR links via structured commands", async () => {
    const gitStatus = {
      is_git_repo: true,
      branch: "chat-7277",
      detached: false,
      ahead: 2,
      behind: 0,
      dirty_count: 3,
      staged_count: 1,
      dirty_added: 12,
      dirty_removed: 4,
      pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
    };
    const commitResult = {
      sha: "a4f2c91d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b",
      short_sha: "a4f2c91",
      summary: "feat(core): refuse live workspace in debug builds",
      files_changed: 3,
      added: 84,
      removed: 19,
      status: {
        ...gitStatus,
        ahead: 3,
        dirty_count: 0,
        staged_count: 0,
        dirty_added: 0,
        dirty_removed: 0,
      },
    };
    const stub = stubBridge({
      chat_git_status: gitStatus,
      chat_git_commit: commitResult,
      chat_git_open_pr:
        "https://github.com/org/repo/compare/chat-7277?expand=1",
    });
    const client = createHostChatClient(stub.bridge);

    expect(await client.gitStatus("c1")).toEqual(gitStatus);
    expect(
      await client.gitCommit(
        "c1",
        "feat(core): refuse live workspace in debug builds",
      ),
    ).toEqual(commitResult);
    expect(await client.gitOpenPr("c1", "chat-7277")).toBe(
      "https://github.com/org/repo/compare/chat-7277?expand=1",
    );
    expect(stub.invoke.mock.calls).toEqual([
      ["chat_git_status", { chatId: "c1" }],
      [
        "chat_git_commit",
        {
          chatId: "c1",
          message: "feat(core): refuse live workspace in debug builds",
        },
      ],
      ["chat_git_open_pr", { chatId: "c1", branch: "chat-7277" }],
    ]);

    const malformed = stubBridge({
      chat_git_status: { is_git_repo: "yes" },
    });
    await expect(
      createHostChatClient(malformed.bridge).gitStatus("c1"),
    ).rejects.toThrow();
  });

  it("reads and validates combined attention chats via chat_list_attention", async () => {
    const summary = {
      id: "c1",
      title: "Run tests",
      harness_id: "codex",
      harness_name: "Codex",
      retention: "active",
      activity: "waiting",
      needs_you: true,
      created_at: "2026-12-01T00:00:00Z",
      updated_at: "2026-12-01T00:00:00Z",
      status: {
        rank: "approval",
        unseen: true,
        word: "Approval needed",
      },
      muted: false,
    };
    const archivedSummary = {
      ...summary,
      id: "c2",
      retention: "archived",
    };
    const valid = stubBridge({
      chat_list_attention: {
        active: [summary, archivedSummary],
        archived: [archivedSummary],
      },
    });
    const client = createHostChatClient(valid.bridge);
    const attention = await client.listAttentionChats();
    expect(attention.active.map((row) => row.id)).toEqual(["c1", "c2"]);
    expect(attention.archived.map((row) => row.id)).toEqual(["c2"]);
    expect(valid.invoke).toHaveBeenCalledWith("chat_list_attention", undefined);

    const malformed = stubBridge({
      chat_list_attention: {
        active: [summary],
        archived: [{ id: "bad" }],
      },
    });
    await expect(
      createHostChatClient(malformed.bridge).listAttentionChats(),
    ).rejects.toThrow();

    await expect(
      unavailableChatClient.listAttentionChats(),
    ).rejects.toThrowError("Chat is not available in this build.");
  });

  it("reads, refreshes, and subscribes to monotonic Harness snapshots while ignoring malformed events", async () => {
    const snapshot = {
      seq: 4,
      target_seq: 2,
      harness_id: "codex",
      status: null,
      usage: null,
      catalog: {
        options: null,
        error: null,
        stale: true,
        version: "0.177.4",
      },
      paused: false,
      removed: false,
    };
    const stub = stubBridge({
      chat_harness_snapshots: [snapshot],
      chat_refresh_harness_target: { ...snapshot, seq: 5, target_seq: 3 },
    });
    const client = createHostChatClient(stub.bridge);
    expect(await client.harnessSnapshots?.()).toEqual([snapshot]);
    expect(
      await client.refreshHarnessTarget?.("codex", {
        force: true,
        withUsage: true,
      }),
    ).toEqual({ ...snapshot, seq: 5, target_seq: 3 });
    expect(stub.invoke).toHaveBeenLastCalledWith(
      "chat_refresh_harness_target",
      { harnessId: "codex", force: true, withUsage: true },
    );

    const seen = vi.fn();
    const stop = client.onHarnessSnapshot?.(seen);
    await Promise.resolve();
    stub.events.get("chat-harness-snapshot")?.({ invalid: true });
    stub.events.get("chat-harness-snapshot")?.(snapshot);
    expect(seen).toHaveBeenCalledTimes(1);
    expect(seen).toHaveBeenCalledWith(snapshot);
    stop?.();

    const stopUnavailable = unavailableChatClient.onHarnessSnapshot?.(seen);
    expect(typeof stopUnavailable).toBe("function");
    stopUnavailable?.();
  });

  it("forwards force on harnessOptions only when requested", async () => {
    const stub = stubBridge({
      chat_harness_options: {
        harness_id: "codex",
        models: [],
        permission: null,
        unavailable: null,
      },
    });
    const client = createHostChatClient(stub.bridge);
    await client.harnessOptions("codex");
    expect(stub.invoke).toHaveBeenLastCalledWith("chat_harness_options", {
      harnessId: "codex",
    });
    await client.harnessOptions("codex", undefined, false);
    expect(stub.invoke).toHaveBeenLastCalledWith("chat_harness_options", {
      harnessId: "codex",
    });
    await client.harnessOptions("codex", undefined, true);
    expect(stub.invoke).toHaveBeenLastCalledWith("chat_harness_options", {
      harnessId: "codex",
      force: true,
    });
  });
});
