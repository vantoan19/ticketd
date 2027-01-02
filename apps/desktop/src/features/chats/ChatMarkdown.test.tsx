// @vitest-environment jsdom
import { useState } from "react";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { renderWithReads as render } from "@/test/render-with-reads";
import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { TicketNavigation } from "@/features/tickets/navigation";
import { attachments } from "@/lib/api/attachments";
import { syncApi } from "@/lib/sync-api";
import { deferred } from "@/lib/workspace-reads/test-support";
import { syncReview, type Availability } from "@/lib/sync-review-api";
import { useReplaced, Visibility } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ChatFileStage } from "./ChatFileStage";
import type { TabTarget } from "@/features/tabs/owner-tabs";
import { ChatMarkdown, ChatSendToChatProvider } from "./ChatMarkdown";
import { ChatFilesContext, SentLinksContext } from "./files";
import { ChatClientContext, type ChatClient } from "./client";
import { createMockChatClient } from "./mock-client";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("an agent’s GitHub pull request link opens a comparison only when clicked", async () => {
  const open = vi.fn();
  render(
    <ChatClientContext value={createMockChatClient()}>
      <ChatMarkdown
        chatId="c1"
        folder=""
        source="I opened [pull request #42](https://github.com/Acme/widgets/pull/42). [Other host](https://github.com.example.test/acme/widgets/pull/42)"
        onOpen={open}
      />
    </ChatClientContext>,
  );
  const pr = await screen.findByRole("link", { name: "pull request #42" });
  expect(open).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("link", { name: "Other host" }));
  expect(open).not.toHaveBeenCalled();
  fireEvent.click(pr);
  expect(open).toHaveBeenCalledExactlyOnceWith(
    {
      kind: "pull-request",
      title: "PR #42",
      request: { repository: "acme/widgets", number: 42 },
    },
    pr,
  );
});

test("Chat Markdown only draws an image accepted by the scoped host, with plain path fallback", async () => {
  const image = "data:image/png;base64,aW1hZ2U=";
  const readLocalImage = vi
    .fn<ChatClient["readLocalImage"]>()
    .mockImplementation(async (_chat, path) => {
      if (path === "art/results chart.png") return image;
      throw new Error("Not a Chat-folder image");
    });
  const open = vi.fn();
  render(
    <ChatClientContext value={{ ...createMockChatClient(), readLocalImage }}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source={[
          "![Results](<art/results chart.png>)",
          "![Private](../private.png)",
          "![Remote](https://example.test/remote.png)",
          "![Active](data:image/svg+xml;base64,PHN2Zz4=)",
        ].join("\n\n")}
        onOpen={open}
      />
    </ChatClientContext>,
  );
  const shown = await screen.findByRole("img", { name: "Results" });
  expect(shown.getAttribute("src")).toBe(image);
  expect(screen.getByText("../private.png")).toBeTruthy();
  expect(screen.getByText("https://example.test/remote.png")).toBeTruthy();
  expect(screen.getByText("data:image/svg+xml;base64,PHN2Zz4=")).toBeTruthy();
  expect(screen.getAllByRole("img")).toEqual([shown]);
  expect(readLocalImage.mock.calls).toEqual([
    ["c1", "art/results chart.png"],
    ["c1", "../private.png"],
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Open Results" }));
  expect(open).toHaveBeenCalledExactlyOnceWith(
    {
      kind: "image",
      path: "art/results chart.png",
      src: image,
      title: "results chart.png",
    },
    expect.any(HTMLElement),
  );
});

test("an unverified answer path needs a real activation on its own Open action", async () => {
  const client = createMockChatClient();
  const onOpen = vi.fn();
  const clicked = vi.fn();
  render(
    <ChatClientContext
      value={{
        ...client,
        hasLocalFile: async () => "ask",
        previewClickedFile: clicked,
      }}
    >
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source="[View report](/tmp/review.txt) and ![Secret](/tmp/private.png)"
        onOpen={onOpen}
      />
    </ChatClientContext>,
  );
  const action = await screen.findByRole("button", {
    name: "Open /tmp/review.txt",
  });
  expect(screen.queryByRole("button", { name: "View report" })).toBeNull();
  expect(screen.queryByRole("button", { name: /private\.png/ })).toBeNull();
  expect(clicked).not.toHaveBeenCalled();
  fireEvent.click(action);
  window.postMessage({ type: "open", path: "/tmp/private.png" }, "*");
  await act(async () => {});
  expect(clicked).not.toHaveBeenCalled();
  expect(onOpen).not.toHaveBeenCalled();
});

test("an explicit network file link offers its actual destination separately", async () => {
  const check = vi.fn<ChatClient["hasLocalFile"]>().mockResolvedValue("ask");
  const client = createMockChatClient();
  render(
    <ChatClientContext value={{ ...client, hasLocalFile: check }}>
      <ChatMarkdown
        chatId="c1"
        folder="C:/Project"
        source="[Example](file://reports/finance/q1.txt) and [website](https://reports/finance/q1.txt)"
        onOpen={vi.fn()}
      />
    </ChatClientContext>,
  );
  expect(
    await screen.findByRole("button", {
      name: "Open //reports/finance/q1.txt",
    }),
  ).toBeTruthy();
  expect(check).not.toHaveBeenCalled();
});

test("uses a titled warning's first line as its heading and keeps title and body links", async () => {
  const open = vi.fn();
  const client = createMockChatClient();
  vi.spyOn(client, "hasLocalFile").mockResolvedValue(true);
  render(
    <ChatClientContext value={client}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source={[
          "> [!WARNING] Set the workspace in src/storage.rs:42",
          "> Check src/storage.rs:43 before continuing.",
        ].join("\n")}
        onOpen={open}
      />
    </ChatClientContext>,
  );

  const warning = screen.getByRole("note", {
    name: "Warning: Set the workspace in src/storage.rs:42",
  });
  expect(warning.textContent).toBe(
    "Set the workspace in src/storage.rs:42Check src/storage.rs:43 before continuing.",
  );
  fireEvent.click(
    await within(warning).findByRole("button", { name: "src/storage.rs:42" }),
  );
  fireEvent.click(
    within(warning).getByRole("button", { name: "src/storage.rs:43" }),
  );
  expect(open).toHaveBeenCalledTimes(2);
});

test("opens an existing file at its line and leaves missing paths as text", async () => {
  const onOpen = vi.fn();
  const client = createMockChatClient();
  vi.spyOn(client, "hasLocalFile").mockImplementation(async (_chat, path) =>
    ["src/auth/tokens.ts", "docs/guide.md"].includes(path),
  );
  render(
    <ChatClientContext value={client}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source="See src/auth/tokens.ts:42, `storage.rs:43`, and [the guide](docs/guide.md). Call `inlineFn()` and visit https://example.com:8080/foo.ts:12."
        onOpen={onOpen}
      />
    </ChatClientContext>,
  );

  const chip1 = await screen.findByRole("button", {
    name: "src/auth/tokens.ts:42",
  });
  expect(screen.queryByRole("button", { name: "storage.rs:43" })).toBeNull();
  expect(chip1.className).toContain("file-line-chip");

  const code = screen.getByText("inlineFn()");
  expect(code.tagName).toBe("CODE");
  expect(screen.queryByRole("button", { name: /example\.com/ })).toBeNull();
  expect(screen.queryByRole("button", { name: /foo\.ts:12/ })).toBeNull();

  fireEvent.click(chip1);
  expect(onOpen).toHaveBeenCalledWith(
    { kind: "file", title: "tokens.ts", path: "src/auth/tokens.ts", line: 42 },
    chip1,
  );
  const guide = await screen.findByRole("button", { name: "the guide" });
  fireEvent.click(guide);
  expect(onOpen).toHaveBeenCalledWith(
    { kind: "file", title: "guide.md", path: "docs/guide.md" },
    guide,
  );
});

test("groups 2+ consecutive local media and PDF proofs into .rich-media-grid and opens preview", async () => {
  const beforeImg = "data:image/png;base64,YmVmb3Jl";
  const afterImg = "data:image/png;base64,YWZ0ZXI=";
  const readLocalImage = vi
    .fn<ChatClient["readLocalImage"]>()
    .mockImplementation(async (_chat, path) => {
      if (path === "art/before.png") return beforeImg;
      if (path === "art/after.png") return afterImg;
      throw new Error("Missing");
    });
  const onOpen = vi.fn();

  const { container } = render(
    <ChatClientContext value={{ ...createMockChatClient(), readLocalImage }}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source={[
          "![Before](art/before.png)",
          "![After](art/after.png)",
          "[Release Audit](docs/audit.pdf)",
        ].join("\n\n")}
        onOpen={onOpen}
      />
    </ChatClientContext>,
  );

  const grid = container.querySelector(".rich-media-group .rich-media-grid");
  expect(grid).not.toBeNull();
  expect(within(grid as HTMLElement).getAllByText("PNG")).toHaveLength(2);
  expect(within(grid as HTMLElement).getByText("PDF")).toBeTruthy();

  const beforeBtn = await screen.findByRole("button", { name: "Open Before" });
  fireEvent.click(beforeBtn);
  expect(onOpen).toHaveBeenCalledWith(
    {
      kind: "image",
      title: "before.png",
      path: "art/before.png",
      src: beforeImg,
    },
    beforeBtn,
    expect.any(Array),
  );
});

test("renders standalone ticketd://ticket/ block links as WorkspaceEntityCard enriched via SentLinksContext", () => {
  const openTicket = vi.fn();
  render(
    <ChatClientContext value={createMockChatClient()}>
      <TicketNavigation.Provider value={openTicket}>
        <SentLinksContext.Provider
          value={{
            links: [
              {
                kind: "ticket",
                id: "t-692",
                reference: "T-UB692",
                title: "Add dev workspace guard",
                status: "In review",
              },
            ],
            trashed: [],
          }}
        >
          <ChatMarkdown
            chatId="c1"
            folder="/work/project"
            source="[T-UB692](ticketd://ticket/T-UB692)"
            onOpen={vi.fn()}
          />
        </SentLinksContext.Provider>
      </TicketNavigation.Provider>
    </ChatClientContext>,
  );

  expect(screen.getByText("Add dev workspace guard")).toBeTruthy();
  expect(screen.getByText("In review")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open T-UB692" }));
  expect(openTicket).toHaveBeenCalledExactlyOnceWith("T-UB692");
});

test("renders visual and ticketd-visual fenced blocks wired to ChatSendToChatContext", () => {
  const sendToChat = vi.fn();
  const payload = JSON.stringify({
    title: "Diff Summary",
    kpis: [{ label: "Files", value: "4" }],
    prompt: "Check the 4 modified files.",
  });

  render(
    <ChatClientContext value={createMockChatClient()}>
      <ChatSendToChatProvider value={sendToChat}>
        <ChatMarkdown
          chatId="c1"
          folder="/work/project"
          source={["```visual", payload, "```"].join("\n")}
          onOpen={vi.fn()}
        />
      </ChatSendToChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(screen.getByRole("button", { name: "Send to Chat" }));
  expect(sendToChat).toHaveBeenCalledExactlyOnceWith(
    "Check the 4 modified files.",
    "Diff Summary",
  );
});

test("groups ticketd://attachment/ images without nested buttons and renders AttachedProofCard when resolved", async () => {
  const resolveSpy = vi
    .spyOn(attachments, "resolve")
    .mockImplementation(async (uri) => {
      if (uri === "ticketd://attachment/ws/att-1") {
        return {
          id: "att-1",
          display_name: "Screenshot one",
          original_filename: "shot-one.png",
          size_bytes: 1200,
          kind: "local_snapshot" as const,
          locator: "attachment/bytes/att-1",
        };
      }
      throw new Error("missing");
    });
  vi.spyOn(attachments, "workspaceId").mockResolvedValue("ws");
  const onOpen = vi.fn();

  const { container } = render(
    <ChatClientContext value={createMockChatClient()}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source={[
          "![Before](ticketd://attachment/ws/att-1)",
          "![Missing](ticketd://attachment/ws/att-missing)",
        ].join("\n\n")}
        onOpen={onOpen}
      />
    </ChatClientContext>,
  );

  const grid = container.querySelector(".rich-media-group .rich-media-grid");
  expect(grid).not.toBeNull();
  // Even before resolution completes, never nest <button> inside <button>.
  expect(grid?.querySelectorAll("button button")).toHaveLength(0);

  await waitFor(() => {
    expect(resolveSpy).toHaveBeenCalledWith("ticketd://attachment/ws/att-1");
    expect(resolveSpy).toHaveBeenCalledWith(
      "ticketd://attachment/ws/att-missing",
    );
  });

  expect(grid?.querySelectorAll("button button")).toHaveLength(0);
  // Resolved image uses AttachedProofCard with extension badge PNG; unresolved uses fallback tile.
  expect(within(grid as HTMLElement).getByText("PNG")).toBeTruthy();
  const missingBtn = screen.getByRole("button", { name: "Open Missing" });
  expect(missingBtn.querySelector(".rich-media-tile")).not.toBeNull();

  const beforeBtn = screen.getByRole("button", { name: "Open Before" });
  fireEvent.click(beforeBtn);
  expect(onOpen).toHaveBeenCalledWith(
    {
      kind: "attachment",
      title: "Before",
      target: { uri: "ticketd://attachment/ws/att-1" },
    },
    beforeBtn,
    expect.any(Array),
  );
});

test("Chat proof thumbnails show the payload linked by each attachment URI", async () => {
  const file = {
    id: "shot",
    display_name: "Screenshot",
    original_filename: "shot.png",
    size_bytes: 1200,
    kind: "local_snapshot" as const,
    locator: "shot/bytes/shot.png",
  };
  const kept = {
    ...file,
    locator: "kept/bytes/shot.png",
    kept_version: {
      id: "kept",
      filename: "shot.png",
      size_bytes: 1200,
      first_saved_at: null,
      saved_at: null,
      author: null,
      label: "Review copy",
      current: false,
    },
  };
  vi.spyOn(syncReview, "availability").mockResolvedValue([
    { id: file.id, state: "downloaded", progress: null },
  ]);
  let current = file;
  vi.spyOn(attachments, "resolve").mockImplementation(async (uri) =>
    uri.endsWith("~kept") ? kept : current,
  );
  vi.spyOn(attachments, "workspaceId").mockResolvedValue("ws");
  vi.spyOn(attachments, "preview").mockImplementation(
    async (_workspace, id) => ({
      attachment: id === "shot~kept" ? kept : current,
      status: "available",
      media_type: "image/png",
      message: null,
      can_open: true,
      usage: { total: 0, entries: [], legacy_drafts_pending: false },
    }),
  );
  vi.spyOn(attachments, "mediaUrl").mockImplementation(
    (_workspace, id, locator) => `/preview/${id}/${locator}`,
  );

  const client = createMockChatClient();
  const onOpen = vi.fn();
  const signal = fakeChangeSignal();
  const transcript = (
    <TestReads signal={signal}>
      <ChatClientContext value={client}>
        <ChatMarkdown
          chatId="c1"
          folder="/work/project"
          source={[
            "![Kept](ticketd://attachment/ws/shot~kept)",
            "![Current](ticketd://attachment/ws/shot)",
          ].join("\n\n")}
          onOpen={onOpen}
        />
      </ChatClientContext>
    </TestReads>
  );
  render(transcript);

  const keptImage = await waitFor(() =>
    within(screen.getByRole("button", { name: "Open Kept" })).getByAltText(""),
  );
  const currentImage = await waitFor(() =>
    within(screen.getByRole("button", { name: "Open Current" })).getByAltText(
      "",
    ),
  );
  const keptSrc = "/preview/shot~kept/kept/bytes/shot.png";
  expect(keptImage.getAttribute("src")).toBe(keptSrc);
  expect(currentImage.getAttribute("src")).toBe(
    "/preview/shot/shot/bytes/shot.png",
  );
  fireEvent.load(keptImage);
  fireEvent.load(currentImage);

  const keptCard = screen.getByRole("button", { name: "Open Kept" });
  const currentCard = screen.getByRole("button", { name: "Open Current" });

  current = { ...file, locator: "replacement/bytes/shot.png" };
  act(() => signal.change());

  await waitFor(() => {
    expect(currentCard.querySelector("img")?.getAttribute("src")).toBe(
      "/preview/shot/replacement/bytes/shot.png",
    );
    expect(keptCard.querySelector("img")?.getAttribute("src")).toBe(keptSrc);
  });
});

test("a current Workspace Attachment linked in Chat waits for a successful storage read", async () => {
  const file = {
    id: "shot",
    display_name: "Screenshot",
    original_filename: "shot.png",
    size_bytes: 1200,
    kind: "local_snapshot" as const,
    locator: "shot/bytes/shot.png",
  };
  vi.spyOn(attachments, "resolve").mockResolvedValue(file);
  vi.spyOn(attachments, "workspaceId").mockResolvedValue("ws");
  const preview = vi
    .spyOn(attachments, "preview")
    .mockImplementation(async () => {
      throw new Error("No local bytes");
    });
  const storage = vi
    .spyOn(syncReview, "availability")
    .mockRejectedValueOnce(new Error("Unavailable"));
  storage.mockResolvedValue([
    { id: file.id, state: "not_downloaded", progress: null },
  ]);
  const download = vi
    .spyOn(syncReview, "download")
    .mockResolvedValue(undefined);
  const client = createMockChatClient();
  const onOpen = vi.fn();
  const signal = fakeChangeSignal();
  function Transcript() {
    const replace = useReplaced();
    return (
      <>
        <button onClick={() => void replace()}>Replace Workspace</button>
        <ChatClientContext value={client}>
          <ChatMarkdown
            chatId="c1"
            folder="/work/project"
            source={[
              "![Current](ticketd://attachment/ws/shot)",
              "[Audit](docs/audit.pdf)",
            ].join("\n\n")}
            onOpen={onOpen}
          />
        </ChatClientContext>
      </>
    );
  }
  render(
    <TestReads signal={signal}>
      <Transcript />
    </TestReads>,
  );
  await waitFor(() => expect(storage).toHaveBeenCalledWith([file.id]));
  await act(async () => {});
  expect(screen.getByRole("button", { name: "Open Current" })).toBeTruthy();
  expect(preview).not.toHaveBeenCalled();
  expect(download).not.toHaveBeenCalled();

  await act(async () => signal.change());
  expect(storage).toHaveBeenCalledTimes(2);
  expect(preview).not.toHaveBeenCalled();

  storage.mockResolvedValue([
    { id: file.id, state: "downloading", progress: 41 },
  ]);
  await act(async () => signal.change());
  expect(preview).not.toHaveBeenCalled();

  let resolveOld!: (
    answer: Awaited<ReturnType<typeof syncReview.availability>>,
  ) => void;
  storage.mockImplementationOnce(
    () => new Promise((resolve) => (resolveOld = resolve)),
  );
  await act(async () => signal.change());
  expect(storage).toHaveBeenCalledTimes(4);

  storage.mockResolvedValue([
    { id: file.id, state: "not_downloaded", progress: null },
  ]);
  await act(async () =>
    fireEvent.click(screen.getByRole("button", { name: "Replace Workspace" })),
  );
  expect(storage.mock.calls.length).toBeGreaterThan(4);
  await act(async () =>
    resolveOld([{ id: file.id, state: "downloaded", progress: null }]),
  );
  expect(preview).not.toHaveBeenCalled();

  storage.mockResolvedValue([
    { id: file.id, state: "downloaded", progress: null },
  ]);
  await act(async () => signal.change());
  await waitFor(() =>
    expect(preview).toHaveBeenCalledWith("ws", file.id, true),
  );
  expect(download).not.toHaveBeenCalled();
});

test("excludes non-media attachments from .rich-media-grid and renders them below as cards", async () => {
  vi.spyOn(attachments, "resolve").mockImplementation(async (uri) => {
    const map: Record<string, { id: string; original_filename: string }> = {
      "ticketd://attachment/ws/img1": {
        id: "img1",
        original_filename: "a.png",
      },
      "ticketd://attachment/ws/pdf1": {
        id: "pdf1",
        original_filename: "spec.pdf",
      },
      "ticketd://attachment/ws/txt1": {
        id: "txt1",
        original_filename: "notes.txt",
      },
      "ticketd://attachment/ws/zip1": {
        id: "zip1",
        original_filename: "bundle.zip",
      },
    };
    const match = map[uri];
    if (!match) throw new Error("not found");
    return {
      id: match.id,
      display_name: match.original_filename,
      original_filename: match.original_filename,
      size_bytes: 512,
      kind: "local_snapshot" as const,
      locator: `attachment/bytes/${match.id}`,
    };
  });
  vi.spyOn(attachments, "workspaceId").mockResolvedValue("ws");
  const onOpen = vi.fn();

  const { container } = render(
    <ChatClientContext value={createMockChatClient()}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source={[
          "![Screen A](ticketd://attachment/ws/img1)",
          "[Spec](ticketd://attachment/ws/pdf1)",
          "[notes.txt](ticketd://attachment/ws/txt1)",
          "[bundle.zip](ticketd://attachment/ws/zip1)",
        ].join("\n\n")}
        onOpen={onOpen}
      />
    </ChatClientContext>,
  );

  await waitFor(() => {
    const grid = container.querySelector(".rich-media-group .rich-media-grid");
    expect(grid).not.toBeNull();
    expect(within(grid as HTMLElement).getAllByRole("button")).toHaveLength(2);
  });

  const grid = container.querySelector(
    ".rich-media-group .rich-media-grid",
  ) as HTMLElement;
  expect(within(grid).queryByText("notes.txt")).toBeNull();
  expect(within(grid).queryByText("bundle.zip")).toBeNull();

  const cards = container.querySelectorAll("[data-cards]");
  expect(cards).toHaveLength(2);
  expect(screen.getByText("notes.txt")).toBeTruthy();
  expect(screen.getByText("bundle.zip")).toBeTruthy();

  fireEvent.click(within(grid).getByRole("button", { name: "Open Spec" }));
  expect(onOpen).toHaveBeenCalledWith(
    {
      kind: "attachment",
      title: "Spec",
      target: { uri: "ticketd://attachment/ws/pdf1" },
    },
    expect.any(HTMLElement),
    expect.any(Array),
  );
});

test("a linked text Attachment shows a local excerpt and a failed link can still open", async () => {
  const notes = {
    id: "notes",
    display_name: "Test notes.txt",
    original_filename: "Test notes.txt",
    size_bytes: 64,
    kind: "local_snapshot" as const,
    locator: "attachment/bytes/notes",
  };
  vi.spyOn(syncReview, "availability").mockResolvedValue([
    { id: notes.id, state: "downloaded", progress: null },
  ]);
  const notesUri = "ticketd://attachment/ws/notes";
  const goneUri = "ticketd://attachment/ws/gone";
  vi.spyOn(attachments, "resolve").mockImplementation(async (uri) => {
    if (uri === notesUri) return notes;
    throw new Error("Attachment unavailable");
  });
  vi.spyOn(attachments, "workspaceId").mockResolvedValue("ws");
  const read = vi.spyOn(attachments, "preview").mockResolvedValue({
    attachment: notes,
    status: "unsupported",
    can_open: true,
    text_excerpt: { text: "Two groups tested uploads.", truncated: false },
  } as Awaited<ReturnType<typeof attachments.preview>>);
  const onOpen = vi.fn();
  render(
    <ChatMarkdown
      chatId="c1"
      folder="/work/project"
      source={`[${notes.display_name}](${notesUri})\n\n[Old report.html](${goneUri})`}
      onOpen={onOpen}
    />,
  );

  expect(await screen.findByText("Two groups tested uploads.")).toBeTruthy();
  expect(read).toHaveBeenCalledWith("ws", "notes", true);
  const fallback = screen.getByRole("button", { name: "Old report.html" });
  fireEvent.click(fallback);
  expect(onOpen).toHaveBeenCalledWith(
    { kind: "attachment", title: "Old report.html", target: { uri: goneUri } },
    fallback,
    [
      {
        kind: "attachment",
        title: "Test notes.txt",
        target: { uri: notesUri },
      },
      {
        kind: "attachment",
        title: "Old report.html",
        target: { uri: goneUri },
      },
    ],
  );
});

test("opens local workspace PDFs via onOpenWorkspaceFile in both < 2 chip and >= 2 grid without calling attachment preview", async () => {
  vi.spyOn(attachments, "resolve").mockResolvedValue({
    id: "txt1",
    display_name: "notes.txt",
    original_filename: "notes.txt",
    size_bytes: 120,
    kind: "local_snapshot" as const,
    locator: "attachment/bytes/txt1",
  });
  const openWorkspaceFile = vi.fn().mockResolvedValue(undefined);
  const onOpen = vi.fn();

  const { unmount } = render(
    <ChatClientContext value={createMockChatClient()}>
      <ChatFilesContext.Provider
        value={{
          folder: "project",
          chatId: "c1",
          folderPath: "/work/project",
          open: openWorkspaceFile,
          preview: onOpen,
        }}
      >
        <ChatMarkdown
          chatId="c1"
          folder="/work/project"
          source={[
            "[Audit Report](docs/audit.pdf)",
            "[notes.txt](ticketd://attachment/ws/txt1)",
          ].join("\n\n")}
          onOpen={onOpen}
        />
      </ChatFilesContext.Provider>
    </ChatClientContext>,
  );

  const chip = screen.getByRole("button", { name: "Audit Report" });
  expect(chip.className).toContain("file-line-chip");
  fireEvent.click(chip);
  expect(openWorkspaceFile).toHaveBeenCalledExactlyOnceWith("docs/audit.pdf");
  expect(onOpen).not.toHaveBeenCalled();
  unmount();

  openWorkspaceFile.mockClear();
  render(
    <ChatClientContext value={createMockChatClient()}>
      <ChatFilesContext.Provider
        value={{
          folder: "project",
          chatId: "c1",
          folderPath: "/work/project",
          open: openWorkspaceFile,
          preview: onOpen,
        }}
      >
        <ChatMarkdown
          chatId="c1"
          folder="/work/project"
          source={[
            "[Audit One](docs/audit-1.pdf)",
            "[Audit Two](docs/audit-2.pdf)",
          ].join("\n\n")}
          onOpen={onOpen}
        />
      </ChatFilesContext.Provider>
    </ChatClientContext>,
  );

  fireEvent.click(screen.getByRole("button", { name: "Open Audit One" }));
  expect(openWorkspaceFile).toHaveBeenCalledExactlyOnceWith("docs/audit-1.pdf");
  expect(onOpen).not.toHaveBeenCalled();

  // Without ChatFilesContext.open, clicking grouped local PDF never passes raw local path to attachment preview.
  cleanup();
  render(
    <ChatClientContext value={createMockChatClient()}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source={[
          "[Audit One](docs/audit-1.pdf)",
          "[Audit Two](docs/audit-2.pdf)",
        ].join("\n\n")}
        onOpen={onOpen}
      />
    </ChatClientContext>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Open Audit One" }));
  expect(onOpen).not.toHaveBeenCalled();
});

test("rich-blocks CSS keeps paper backdrop for visual frames/PDF stills, footer wrap, and 44px coarse targets", () => {
  const rolesCss = readFileSync(
    join(__dirname, "../../components/ui/surface-roles/chats-rich-blocks.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const layoutCss = readFileSync(
    join(__dirname, "rich-blocks.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");

  expect(rolesCss).toMatch(
    /\.rich-visual-frame iframe\s*\{\s*background:\s*white;/,
  );
  expect(rolesCss).toMatch(
    /\.rich-media-pdf-still\[data-paper\]\s*\{\s*background:\s*white;/,
  );
  expect(layoutCss).toMatch(/\.rich-card-footer\s*\{[^}]*flex-wrap:\s*wrap;/);
  expect(layoutCss).toMatch(
    /@media \(pointer: coarse\)\s*\{[\s\S]*?\.rich-card-footer-actions button,[\s\S]*?\.rich-card \.markdown-code-block button[\s\S]*?min-width:\s*44px;\s*min-height:\s*44px;/,
  );
});

function OpenableProof({ uri }: { uri: string }) {
  const [opened, setOpened] = useState<TabTarget>();
  const replace = useReplaced();
  return (
    <>
      <button onClick={() => void replace()}>Replace Workspace</button>
      <Visibility hidden={Boolean(opened)}>
        <ChatMarkdown
          chatId="c1"
          folder="/work/project"
          source={`![Shot](${uri})\n\n[Audit](docs/audit.pdf)`}
          onOpen={setOpened}
        />
      </Visibility>
      {opened && (
        <ChatFileStage
          chatId="c1"
          tab={{ ...opened, key: "shot", preview: false }}
        />
      )}
    </>
  );
}

const workspaceShot = {
  id: "shot",
  display_name: "shot.png",
  original_filename: "shot.png",
  size_bytes: 100,
  kind: "local_snapshot" as const,
  locator: "shot/bytes/shot.png",
};
const workspaceShotPreview = {
  attachment: workspaceShot,
  status: "available" as const,
  media_type: "image/png" as const,
  can_open: true,
  message: null,
  usage: { total: 0, entries: [], legacy_drafts_pending: false },
};

function serveOnDemandSettings() {
  vi.spyOn(syncApi, "settings").mockResolvedValue({
    attachment_download: "automatic",
    desktop_name: "Laptop",
    device_code: "AB",
    poll_interval_secs: 30,
  });
}

test("opening a linked File retries storage before downloading, then discards an old Workspace answer", async () => {
  const file = workspaceShot;
  const uri = "ticketd://attachment/ws/shot";
  vi.spyOn(attachments, "mediaUrl").mockReturnValue("/shot.png");
  const resolve = vi.spyOn(attachments, "resolve").mockResolvedValue(file);
  vi.spyOn(attachments, "workspaceId").mockResolvedValue("ws");
  const preview = vi
    .spyOn(attachments, "preview")
    .mockResolvedValue(workspaceShotPreview);
  const storage = vi
    .spyOn(syncReview, "availability")
    .mockRejectedValue(new Error("Unavailable"));
  serveOnDemandSettings();
  const downloaded = deferred<void>();
  const download = vi
    .spyOn(syncReview, "download")
    .mockReturnValue(downloaded.promise);
  const signal = fakeChangeSignal();
  const reply = (
    state: Availability["state"],
    progress: number | null = null,
  ) => [{ id: file.id, state, progress }];
  render(
    <TestReads signal={signal}>
      <OpenableProof uri={uri} />
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Open Shot" }));
  const failure = await screen.findByRole("alert");
  expect(failure.textContent).toMatch(/check where the file is stored/i);
  expect(resolve).toHaveBeenCalledWith(uri);
  expect(preview).not.toHaveBeenCalled();
  expect(download).not.toHaveBeenCalled();

  storage.mockResolvedValue(reply("not_downloaded"));
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  const downloadButton = await screen.findByRole("button", {
    name: /^Download ·/,
  });
  expect(preview).not.toHaveBeenCalled();
  expect(download).not.toHaveBeenCalled();
  fireEvent.click(downloadButton);
  expect(download).toHaveBeenCalledWith(file.id);
  storage.mockResolvedValue(reply("downloading", 41));
  await act(async () => signal.change());
  const progress = await screen.findByRole("progressbar", {
    name: "Download progress",
  });
  expect(progress.getAttribute("aria-valuenow")).toBe("41");
  expect(preview).not.toHaveBeenCalled();

  storage.mockResolvedValue(reply("downloaded"));
  await act(async () => downloaded.resolve());
  expect(
    await screen.findByRole("img", { name: file.display_name }),
  ).toBeTruthy();
  expect(preview).toHaveBeenCalledExactlyOnceWith("ws", file.id);

  const old = deferred<Availability[]>();
  storage.mockReturnValueOnce(old.promise);
  await act(async () => signal.change());
  storage.mockRejectedValue(new Error("Replacement storage unavailable"));
  fireEvent.click(screen.getByRole("button", { name: "Replace Workspace" }));
  await screen.findByRole("alert");
  await act(async () => old.resolve(reply("downloaded")));
  expect(screen.queryByRole("img", { name: file.display_name })).toBeNull();
  expect(preview).toHaveBeenCalledTimes(1);
  expect(download).toHaveBeenCalledTimes(1);
});

test("a linked kept version can be downloaded independently of current File storage", async () => {
  const file = workspaceShot;
  const kept = {
    id: "kept",
    filename: "shot.png",
    size_bytes: 100,
    first_saved_at: null,
    saved_at: null,
    author: null,
    label: "Reviewed",
    current: false,
  };
  vi.spyOn(attachments, "resolve").mockResolvedValue({
    ...file,
    kept_version: kept,
  });
  vi.spyOn(attachments, "workspaceId").mockResolvedValue("ws");
  vi.spyOn(syncReview, "availability").mockRejectedValue(
    new Error("Current storage unavailable"),
  );
  vi.spyOn(attachments, "mediaUrl").mockReturnValue("/kept.png");
  serveOnDemandSettings();
  let downloaded = false;
  const download = vi
    .spyOn(attachments, "downloadRevision")
    .mockImplementation(async () => {
      downloaded = true;
    });
  const preview = vi
    .spyOn(attachments, "preview")
    .mockImplementation(async (_workspace, id) => {
      expect(id).toBe("shot~kept");
      return downloaded
        ? workspaceShotPreview
        : { ...workspaceShotPreview, status: "missing" };
    });
  render(<OpenableProof uri="ticketd://attachment/ws/shot~kept" />, {
    wrapper: TestReads,
  });
  fireEvent.click(await screen.findByRole("button", { name: "Open Shot" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Download version" }),
  );
  expect(
    await screen.findByRole("img", { name: file.display_name }),
  ).toBeTruthy();
  expect(download).toHaveBeenCalledExactlyOnceWith(file.id, kept.id);
  expect(preview).toHaveBeenCalledWith("ws", "shot~kept");
});

test("a single linked Workspace image stays a label until storage confirms its bytes", async () => {
  const signal = fakeChangeSignal();
  const shot = {
    id: "shot",
    display_name: "Screenshot",
    original_filename: "shot.png",
    kind: "local_snapshot" as const,
    size_bytes: 12,
    locator: "shot/bytes/shot.png",
  };
  vi.spyOn(attachments, "resolve").mockResolvedValue(shot);
  const availability = vi
    .spyOn(syncReview, "availability")
    .mockRejectedValueOnce(new Error("Storage check failed"))
    .mockResolvedValueOnce([
      { id: shot.id, state: "downloaded", progress: null },
    ])
    .mockResolvedValue([]);
  const inspect = vi.spyOn(attachments, "preview").mockResolvedValue({
    attachment: shot,
    status: "available",
    media_type: "image/png",
    message: null,
    can_open: true,
    usage: { total: 0, entries: [], legacy_drafts_pending: false },
  });
  vi.spyOn(attachments, "mediaUrl").mockReturnValue("/preview/shot");
  render(
    <TestReads signal={signal}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source="![Screenshot](ticketd://attachment/ws/shot)"
        onOpen={vi.fn()}
      />
    </TestReads>,
  );

  await act(async () => {});
  expect(availability).toHaveBeenCalledWith(["shot"]);
  expect(screen.getByText("Screenshot")).toBeTruthy();
  expect(screen.queryByRole("img")).toBeNull();
  expect(inspect).not.toHaveBeenCalled();

  await act(async () => signal.change());
  expect(await screen.findByRole("img", { name: "Screenshot" })).toBeTruthy();
  expect(inspect).toHaveBeenCalledExactlyOnceWith("ws", "shot");

  await act(async () => signal.change());
  expect(screen.queryByRole("img")).toBeNull();
  expect(screen.getByText("Screenshot")).toBeTruthy();
  expect(inspect).toHaveBeenCalledTimes(1);
});

test("a stale storage answer keeps a rendered Chat thumbnail but doesn't start another", async () => {
  const signal = fakeChangeSignal();
  vi.spyOn(attachments, "resolve").mockResolvedValue(workspaceShot);
  vi.spyOn(attachments, "workspaceId").mockResolvedValue("ws");
  vi.spyOn(attachments, "mediaUrl").mockReturnValue("/shot.png");
  const preview = vi
    .spyOn(attachments, "preview")
    .mockResolvedValue(workspaceShotPreview);
  const availability = vi
    .spyOn(syncReview, "availability")
    .mockResolvedValue([
      { id: workspaceShot.id, state: "downloaded", progress: null },
    ]);
  const proof = (label: string) => (
    <ChatMarkdown
      chatId="c1"
      folder="/work/project"
      source={`![${label}](ticketd://attachment/ws/shot)\n\n[Audit](docs/audit.pdf)`}
      onOpen={vi.fn()}
    />
  );
  const view = (later: boolean) => (
    <TestReads signal={signal}>
      {proof("First shot")}
      {later && proof("Second shot")}
    </TestReads>
  );
  const { rerender } = render(view(false));
  const first = await screen.findByRole("button", { name: "Open First shot" });
  await waitFor(() => expect(first.querySelector("img")).toBeTruthy());
  const shown = first.querySelector("img")!;
  fireEvent.load(shown);
  expect(shown.hidden).toBe(false);
  expect(preview).toHaveBeenCalledTimes(1);

  availability.mockRejectedValue(new Error("Storage check unavailable"));
  await act(async () => signal.change());
  await waitFor(() => expect(availability).toHaveBeenCalledTimes(2));
  rerender(view(true));
  const second = screen.getByRole("button", { name: "Open Second shot" });
  await act(async () => {});
  expect(first.querySelector("img")).toBe(shown);
  expect(second.querySelector("img")).toBeNull();
  expect(preview).toHaveBeenCalledTimes(1);
  const group = second.closest<HTMLElement>(".rich-media-group")!;
  const failure = within(group).getByRole("alert");
  availability.mockResolvedValue([
    { id: workspaceShot.id, state: "downloaded", progress: null },
  ]);
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(second.querySelector("img")).toBeTruthy());
  expect(first.querySelector("img")).toBe(shown);
  expect(within(group).queryByRole("alert")).toBeNull();
});
