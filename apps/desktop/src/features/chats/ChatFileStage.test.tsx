// @vitest-environment jsdom
import { renderWithReads as render } from "@/test/render-with-reads";
import { syncReview } from "@/lib/sync-review-api";
import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { attachments } from "@/lib/api/attachments";
import userEvent from "@testing-library/user-event";
import { recordChatGitCommit } from "./chat-git";
import { InlineDiffView } from "./InlineDiffView";
import { ChatFileStage, PickedFileStage } from "./ChatFileStage";
import {
  clickedPreview,
  clickedFileTarget,
  CurrentFileOpener,
  type WorkingFile,
} from "./chat-file-tabs";
import {
  ChatClientContext,
  ChatError,
  localFilePreviewSchema,
  type ChatClient,
} from "./client";
import { createMockChatClient } from "./mock-client";
import { clearQuoteDrafts, quoteDraft } from "./quotes";
import { revalidateSelectionComments } from "./selection-comment-anchors";
import {
  createOwnerTabsRegistry,
  pickedFileTab,
  type OwnerTab,
} from "@/features/tabs/owner-tabs";

vi.mock("@/lib/api/workspace-id", () => ({
  readWorkspaceId: async () => "file-stage-test-workspace",
}));

Element.prototype.scrollIntoView ??= () => {};
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  clearQuoteDrafts();
  cleanup();
  localStorage.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function show(tab: OwnerTab, overrides: Partial<ChatClient>, working = false) {
  return render(
    <ChatClientContext value={{ ...createMockChatClient(), ...overrides }}>
      <ChatFileStage chatId="current-chat" tab={tab} working={working} />
    </ChatClientContext>,
  );
}

test("a large Chat log keeps the tail visible while earlier lines are loaded", async () => {
  // jsdom has no layout. Model a scroll pane with 800px of hidden lines.
  vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(480);
  vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockReturnValue(1200);
  const tab: OwnerTab = {
    kind: "file",
    key: "import.log",
    title: "import.log",
    path: "logs/import.log",
    preview: true,
  };
  const refreshFile = vi.fn<ChatClient["refreshFile"]>().mockResolvedValue({
    kind: "log",
    start: 0,
    total_bytes: 44,
    text: "Earlier import record\n",
  });
  const closeFilePreview = vi
    .fn<ChatClient["closeFilePreview"]>()
    .mockResolvedValue(undefined);
  const view = show(tab, {
    previewLocalFile: async () => ({
      kind: "log",
      refresh_id: "receipt",
      refresh_version: 0,
      refresh_paused: true,
      start: 22,
      total_bytes: 44,
      text: "Last import record\n",
    }),
    refreshFile,
    closeFilePreview,
  });
  const tail = await screen.findByText("Last import record");
  const pane = tail.closest(".attachment-preview-stage");
  await waitFor(() => expect(pane?.scrollTop).toBe(800));
  fireEvent.click(screen.getByRole("button", { name: "Show earlier lines" }));
  expect(await screen.findByText("Earlier import record")).toBeTruthy();
  expect(screen.getByText("Last import record")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Show earlier lines" }),
  ).toBeNull();
  expect(refreshFile).toHaveBeenCalledExactlyOnceWith(
    "current-chat",
    "receipt",
    22,
    0,
  );
  view.unmount();
  expect(closeFilePreview).toHaveBeenCalledExactlyOnceWith(
    "current-chat",
    "receipt",
  );
});

test("a clicked recording survives panel remount and is revoked with its tab", async () => {
  const registry = createOwnerTabsRegistry();
  const tabs = registry.forOwner({ kind: "chat", id: "current-chat" });
  const recordingId = "f".repeat(32);
  const path = "C:\\Downloads\\recording.mp4";
  const client = {
    ...createMockChatClient(),
    hasLocalFile: vi.fn<ChatClient["hasLocalFile"]>().mockResolvedValue(false),
    openRecording: vi
      .fn<ChatClient["openRecording"]>()
      .mockResolvedValue("http://127.0.0.1:1234/recording/" + "f".repeat(32)),
    closeRecording: vi
      .fn<ChatClient["closeRecording"]>()
      .mockResolvedValue(undefined),
    openFile: vi.fn<ChatClient["openFile"]>().mockResolvedValue(undefined),
  };
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
  const target = clickedFileTarget(
    client,
    "current-chat",
    { kind: "file", title: "recording.mp4", path },
    1,
    {
      value: {
        kind: "recording",
        recording_id: recordingId,
        media_type: "video/mp4",
        total_bytes: 4000,
      },
    },
  );
  const key = tabs.open(target);
  const first = show(tabs.snapshot().open[0]!, client);
  await screen.findByLabelText("recording.mp4", { selector: "video" });
  first.unmount();
  tabs.keep(key);
  expect(client.closeRecording).not.toHaveBeenCalled();
  show(tabs.snapshot().open[0]!, client);
  fireEvent.error(
    await screen.findByLabelText("recording.mp4", { selector: "video" }),
  );
  expect(client.openRecording).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "Open externally" }));
  expect(client.openFile).toHaveBeenCalledWith(
    "current-chat",
    path,
    false,
    recordingId,
  );
  tabs.close(key);
  expect(client.closeRecording).toHaveBeenCalledExactlyOnceWith(recordingId);
});

test("picking a failed recording again plays the new preview", async () => {
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
  const tabs = createOwnerTabsRegistry().forOwner({ kind: "chat", id: "chat" });
  const target = {
    kind: "file",
    title: "demo.mp4",
    path: "demo.mp4",
  } as const;
  const pick = (token: string) => {
    tabs.open({
      ...target,
      [pickedFileTab]: {
        view: {
          kind: "recording",
          media_type: "video/mp4",
          recording_id: token.repeat(32),
          total_bytes: 120,
        },
        recording_url: "http://127.0.0.1:1234/recording/" + token.repeat(32),
      },
    });
    const tab = tabs.snapshot().open[0];
    if (tab?.kind !== "file") throw new Error("Expected a picked file tab");
    return tab;
  };
  const view = render(<PickedFileStage tab={pick("1")} active />);
  fireEvent.error(
    await screen.findByLabelText("demo.mp4", { selector: "video" }),
  );
  expect(screen.getByText("Couldn’t play this recording.")).toBeTruthy();

  view.rerender(<PickedFileStage tab={pick("2")} active />);
  const video = await screen.findByLabelText("demo.mp4", { selector: "video" });
  expect(video.getAttribute("src")).toMatch(/2{32}$/);
});

test.each(["gone", "replaced"] as const)(
  "a paged Chat log keeps earlier lines on append and clears them when %s",
  async (code) => {
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(480);
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(400);
    const first = {
      kind: "log" as const,
      refresh_id: "receipt",
      refresh_version: 0,
      start: 8,
      total_bytes: 18,
      text: "Tail line\n",
    };
    const refreshFile = vi
      .fn<ChatClient["refreshFile"]>()
      .mockResolvedValueOnce({ ...first, start: 0, text: "Earlier\n" })
      .mockResolvedValueOnce({
        ...first,
        refresh_version: 1,
        total_bytes: 27,
        text: "Tail line\nAppended\n",
      })
      .mockResolvedValueOnce({
        ...first,
        refresh_version: 2,
        start: 100,
        total_bytes: 107,
        continued_from: 27,
        text: "Latest\n",
      })
      .mockRejectedValueOnce(new ChatError(code, "Log unavailable"));
    vi.useFakeTimers();
    try {
      await act(async () => {
        show(
          {
            kind: "file",
            key: "log",
            title: "import.log",
            path: "import.log",
            preview: true,
          },
          { previewLocalFile: async () => first, refreshFile },
        );
      });
      await act(async () => {
        fireEvent.click(
          screen.getByRole("button", { name: "Show earlier lines" }),
        );
      });
      expect(screen.getByText("Earlier")).toBeTruthy();
      const pane = screen.getByRole("region", { name: "import.log" });
      fireEvent.scroll(pane, { target: { scrollTop: 12 } });
      await act(() => vi.advanceTimersByTimeAsync(1500));
      expect(screen.getByText("Earlier")).toBeTruthy();
      expect(screen.getByText("Appended")).toBeTruthy();
      expect(screen.getByRole("region", { name: "import.log" })).toBe(pane);
      expect(pane.scrollTop).toBe(12);
      await act(() => vi.advanceTimersByTimeAsync(1500));
      expect(screen.getByText("Earlier")).toBeTruthy();
      expect(pane.scrollTop).toBe(12);
      expect(screen.queryByText("Latest")).toBeNull();
      await act(async () => {
        fireEvent.click(
          screen.getByRole("button", { name: "Show latest lines" }),
        );
      });
      expect(screen.getByText("Latest")).toBeTruthy();
      expect(screen.queryByText("Earlier")).toBeNull();
      await act(() => vi.advanceTimersByTimeAsync(1500));
      expect(screen.queryByText("Latest")).toBeNull();
      expect(screen.queryByText("Earlier")).toBeNull();
      expect(screen.queryByText("Appended")).toBeNull();
      expect(
        screen.getByText(
          code === "gone"
            ? "File no longer available"
            : "The original file changed",
        ),
      ).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  },
);

test("a Chat recording uses a tab-owned player and offers to open it externally when playback fails", async () => {
  const tab: OwnerTab = {
    kind: "file",
    key: "checkout.mov",
    title: "checkout.mov",
    path: "checkout.mov",
    preview: true,
  };
  const recordingId = "f".repeat(32);
  const url = `http://127.0.0.1:43210/recording/${"a".repeat(32)}`;
  const openRecording = vi
    .fn<ChatClient["openRecording"]>()
    .mockResolvedValue(url);
  const closeRecording = vi
    .fn<ChatClient["closeRecording"]>()
    .mockResolvedValue(undefined);
  const openFile = vi.fn<ChatClient["openFile"]>().mockResolvedValue(undefined);
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
  show(tab, {
    previewLocalFile: async () => ({
      kind: "recording",
      recording_id: recordingId,
      media_type: "video/mp4",
      total_bytes: 1_073_741_824,
    }),
    openRecording,
    closeRecording,
    openFile,
  });
  const player = await screen.findByLabelText<HTMLVideoElement>(
    "checkout.mov",
    { selector: "video" },
  );
  expect(player.controls).toBe(true);
  expect(player.crossOrigin).toBe("anonymous");
  expect(player.src).toBe(url);
  expect(openRecording).toHaveBeenCalledExactlyOnceWith(
    "current-chat",
    recordingId,
  );
  fireEvent.error(player);
  expect(screen.getByText("Couldn’t play the recording")).toBeTruthy();
  expect(closeRecording).toHaveBeenCalledExactlyOnceWith(recordingId);
  fireEvent.click(screen.getByRole("button", { name: "Open externally" }));
  expect(openFile).toHaveBeenCalledExactlyOnceWith(
    "current-chat",
    "checkout.mov",
  );
});

test("the Changes file count jumps to a file without changing its fold", async () => {
  const user = userEvent.setup();
  const files = ["src/checkout.ts", "src/retry.ts", "src/payment.ts"].map(
    (path) => ({
      path,
      paths: [path],
      from: null,
      incomplete: false,
      diffs: [],
    }),
  );
  show(
    {
      kind: "turn-changes",
      title: "Turn Changes",
      key: "changes",
      scope: "turn",
      toolId: "edit",
      preview: false,
    },
    {
      turnChanges: async () => ({ files, commands: [], incomplete: false }),
    },
  );
  const fold = await screen.findByRole("button", {
    name: "Fold src/payment.ts",
  });
  await user.click(fold);
  const count = screen.getByRole("button", { name: "3 files" });
  count.focus();
  await user.keyboard("{Enter}{End}{Enter}");

  const destination = screen.getByRole("heading", { name: "src/payment.ts" });
  await waitFor(() => expect(document.activeElement).toBe(destination));
  expect(screen.queryByRole("menu")).toBeNull();
  expect(
    screen
      .getByRole("button", { name: "Unfold src/payment.ts" })
      .getAttribute("aria-expanded"),
  ).toBe("false");
});

test("Turn Changes shows one context line and unfolds longer captured context", async () => {
  const turnChanges = vi.fn<ChatClient["turnChanges"]>().mockResolvedValue({
    files: [
      {
        path: "src/edited.ts",
        paths: ["src/edited.ts", "/work/src/edited.ts"],
        from: null,
        incomplete: false,
        diffs: [
          {
            path: "src/edited.ts",
            binary: false,
            revision: "captured edit",
            hunks: [
              {
                old_start: 1,
                old_count: 4,
                new_start: 1,
                new_count: 4,
                lines: [
                  { kind: "context", text: "context before the edit" },
                  { kind: "remove", text: 'return "before";' },
                  { kind: "add", text: 'return "after";' },
                  { kind: "context", text: "first trailing line" },
                  { kind: "context", text: "second trailing line" },
                ],
              },
            ],
          },
        ],
      },
    ],
    commands: [
      "npm test",
      "npm run typecheck",
      "npm run lint",
      "cargo build",
      "cargo clippy",
      "pytest -v",
      "go test ./...",
    ],
    incomplete: false,
  });
  show(
    {
      kind: "turn-changes",
      title: "Turn Changes",
      key: "changes",
      scope: "turn",
      toolId: "edit",
      path: "/work/src/edited.ts",
      jumpId: 1,
      preview: false,
    },
    { turnChanges },
  );
  const heading = await screen.findByRole("heading", { name: "src/edited.ts" });
  expect(document.activeElement).toBe(heading);
  expect(heading.parentElement?.textContent).toContain("+1 −1");
  expect(screen.getByText("1 file")).toBeTruthy();
  expect(
    screen.queryByText("A command may have changed more files."),
  ).toBeNull();
  for (const text of ['"before"', '"after"']) {
    const word = await screen.findByText(text);
    expect(word.tagName).toBe("MARK");
    expect(word.closest(".hljs-string")).toBeTruthy();
    expect(word.closest("code")?.textContent).toBe(`return ${text};`);
  }
  const context = screen.getByText("context before the edit");
  expect(context.closest("details")).toBeNull();
  expect(
    screen.getByRole("button", { name: "Comment on line 1" }),
  ).toBeTruthy();
  const toggle = screen.getByText("2 unchanged lines");
  const disclosure = toggle.closest("details");
  expect(disclosure?.open).toBe(false);
  fireEvent.click(toggle);
  expect(disclosure?.open).toBe(true);
  expect(screen.getByText("second trailing line")).toBeTruthy();
  const removedLine = screen.getByRole("button", {
    name: "Comment on line 2 (before)",
  });
  fireEvent.click(removedLine);
  fireEvent.change(
    screen.getByRole("textbox", { name: "Comment on line 2 (before)" }),
    {
      target: { value: "Keep the cleanup." },
    },
  );
  fireEvent.click(screen.getByRole("button", { name: "Add to chat" }));
  expect(quoteDraft("current-chat")).toEqual([
    expect.objectContaining({
      source: "src/edited.ts:2 (before)",
      text: "Keep the cleanup.",
      code: expect.objectContaining({ lineText: 'return "before";' }),
    }),
  ]);
});

test("a working file's keyboard comment waits with only its selected line", async () => {
  const user = userEvent.setup();
  const send = vi.fn<ChatClient["send"]>();
  show(
    {
      kind: "file",
      key: "stall",
      title: "stall.ts",
      path: "src/stall.ts",
      preview: true,
    },
    {
      send,
      previewLocalFile: async () => ({
        kind: "text",
        text: "unselected content\n  return after();",
        revision: "opened stall.ts",
      }),
    },
  );
  const line = await screen.findByRole("button", { name: "Comment on line 2" });
  line.focus();
  await user.keyboard("{Enter}");
  const editor = screen.getByRole("textbox", { name: "Comment on line 2" });
  expect(document.activeElement).toBe(editor);
  await user.type(editor, "Please handle a missing total.");
  await user.click(screen.getByRole("button", { name: "Add to chat" }));
  expect(send).not.toHaveBeenCalled();
  expect(quoteDraft("current-chat")).toEqual([
    expect.objectContaining({
      source: "src/stall.ts:2",
      text: "Please handle a missing total.",
      code: expect.objectContaining({ lineText: "  return after();" }),
    }),
  ]);
});

test("reopening a clicked file preserves words typed on its previous revision", async () => {
  const client = createMockChatClient();
  const path = "C:/Temp/working.txt";
  const file = (id: number, text: string) => {
    const target: WorkingFile = {
      kind: "file",
      title: "working.txt",
      path,
      [clickedPreview]: {
        id,
        chatId: "current-chat",
        path,
        value: { kind: "text", text, revision: String(id) },
      },
    };
    return (
      <ChatClientContext value={client}>
        <ChatFileStage
          chatId="current-chat"
          tab={{ ...target, key: path, preview: true }}
        />
      </ChatClientContext>
    );
  };
  const view = render(file(1, "original text"));
  const label = "Comment on line 1";
  fireEvent.click(await screen.findByRole("button", { name: label }));
  fireEvent.change(screen.getByRole("textbox", { name: label }), {
    target: { value: "Please clarify the original sentence." },
  });
  view.rerender(file(2, "replacement text"));
  expect(await screen.findByText("replacement text")).toBeTruthy();
  const retained = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Unsent review comment",
  });
  expect(retained.value).toBe("Please clarify the original sentence.");
  expect(quoteDraft("current-chat")).toEqual([]);
});

test("a 48-file comparison renders only nearby lines of a 10,000-line change", async () => {
  const observations = new Map<Element, IntersectionObserverCallback>();
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(private readonly callback: IntersectionObserverCallback) {}
      observe(target: Element) {
        observations.set(target, this.callback);
      }
      disconnect() {}
    },
  );
  const files = Array.from({ length: 48 }, (_, index) => ({
    path: `file-${index}.txt`,
    paths: [`file-${index}.txt`],
    from: null,
    incomplete: false,
    diffs: [
      {
        path: `file-${index}.txt`,
        binary: false,
        revision: `file ${index} edit`,
        hunks: [
          {
            old_start: 0,
            old_count: 0,
            new_start: 1,
            new_count: index === 0 ? 10_000 : 1,
            lines: Array.from(
              { length: index === 0 ? 10_000 : 1 },
              (_, line) => ({
                kind: "add" as const,
                text: `file ${index}, line ${line + 1}`,
              }),
            ),
          },
        ],
      },
    ],
  }));
  show(
    {
      kind: "turn-changes",
      title: "Turn Changes",
      key: "changes",
      scope: "turn",
      toolId: "edit",
      preview: false,
    },
    { turnChanges: async () => ({ files, commands: [], incomplete: false }) },
  );
  const first = await screen.findByRole("heading", { name: "file-0.txt" });
  const last = screen.getByRole("heading", { name: "file-47.txt" });
  expect(screen.queryByText("file 0, line 1")).toBeNull();
  const section = first.closest("section");
  const firstFile = [...observations.entries()].filter(([element]) =>
    section?.contains(element),
  );
  const [start, end] = [firstFile.at(0)!, firstFile.at(-1)!];
  const enter = (
    [target, callback]: [Element, IntersectionObserverCallback],
    isIntersecting: boolean,
  ) =>
    callback(
      [
        {
          target,
          isIntersecting,
          boundingClientRect: { width: 900 },
        } as IntersectionObserverEntry,
      ],
      {} as IntersectionObserver,
    );
  act(() => enter(start, true));
  expect(screen.getByText("file 0, line 1")).toBeTruthy();
  const label = "Comment on line 1";
  fireEvent.click(screen.getByRole("button", { name: label }));
  fireEvent.change(screen.getByRole("textbox", { name: label }), {
    target: { value: "Keep this draft while I scroll." },
  });
  expect(screen.queryByText("file 0, line 10000")).toBeNull();
  expect(screen.queryByText("file 47, line 1")).toBeNull();
  act(() => {
    enter(start, false);
    enter(end, true);
  });
  expect(screen.queryByText("file 0, line 1")).toBeNull();
  expect(screen.getByText("file 0, line 10000")).toBeTruthy();
  expect(last).toBeTruthy();
  act(() => enter(start, true));
  expect(
    (screen.getByRole("textbox", { name: label }) as HTMLTextAreaElement).value,
  ).toBe("Keep this draft while I scroll.");
});

test("wide Changes can switch columns, with images, moved files and folded noise", async () => {
  let resize: ResizeObserverCallback | undefined;
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: ResizeObserverCallback) {
        resize = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
  const file = (path: string) => ({
    path,
    paths: [path],
    from: null,
    incomplete: false,
    diffs: [],
  });
  const diff = {
    path: "edited.txt",
    binary: false,
    hunks: [
      {
        old_start: 1,
        old_count: 1,
        new_start: 1,
        new_count: 1,
        lines: [
          { kind: "remove" as const, text: "old" },
          { kind: "add" as const, text: "new" },
        ],
      },
    ],
  };
  const image = "data:image/png;base64,QUJD";
  show(
    {
      kind: "turn-changes",
      title: "Turn Changes",
      key: "changes",
      scope: "turn",
      toolId: "edit",
      preview: false,
    },
    {
      turnChanges: async () => ({
        files: [
          { ...file("edited.txt"), diffs: [diff] },
          { ...file("new.txt"), from: "old.txt" },
          {
            ...file("gone.txt"),
            diffs: [{ ...diff, change: "deleted" as const }],
          },
          {
            ...file("logo.png"),
            pictures: { before: image, after: image },
            diffs: [{ ...diff, binary: true }],
          },
          { ...file("package-lock.json"), fold_reason: "lock_file" as const },
          { ...file("dist/compiled.js"), fold_reason: "generated" as const },
          { ...file("public/logo.woff2"), fold_reason: "font" as const },
        ],
        commands: [],
        incomplete: false,
      }),
    },
  );
  await screen.findByRole("heading", { name: "edited.txt" });
  expect(screen.getByText("7 files")).toBeTruthy();
  expect(
    screen.getByRole("heading", { name: "logo.png" }).parentElement
      ?.textContent,
  ).not.toContain("+1");
  expect(screen.queryByRole("button", { name: "Two columns" })).toBeNull();
  act(() =>
    resize?.(
      [{ contentRect: { width: 900 } } as ResizeObserverEntry],
      {} as ResizeObserver,
    ),
  );
  const columns = screen.getByRole("button", { name: "Two columns" });
  expect(columns.getAttribute("aria-pressed")).toBe("true");
  expect(
    screen.getAllByRole("group", { name: "Before and after" }),
  ).toHaveLength(1);
  fireEvent.click(columns);
  expect(screen.queryByRole("group", { name: "Before and after" })).toBeNull();
  expect(screen.getByText("Moved from old.txt")).toBeTruthy();
  expect(screen.getByText("Deleted")).toBeTruthy();
  expect(screen.getByRole("img", { name: "Before" }).getAttribute("src")).toBe(
    image,
  );
  expect(screen.getByRole("img", { name: "After" }).getAttribute("src")).toBe(
    image,
  );
  expect(screen.getByText("Lock file")).toBeTruthy();
  expect(screen.getByText("Generated file")).toBeTruthy();
  expect(screen.getByText("Font")).toBeTruthy();
  for (const path of [
    "package-lock.json",
    "dist/compiled.js",
    "public/logo.woff2",
  ]) {
    expect(
      screen
        .getByRole("button", { name: `Unfold ${path}` })
        .getAttribute("aria-expanded"),
    ).toBe("false");
  }
  expect(
    screen.getAllByRole("heading").map(({ textContent }) => textContent),
  ).toEqual([
    "edited.txt",
    "new.txt",
    "gone.txt",
    "logo.png",
    "package-lock.json",
    "dist/compiled.js",
    "public/logo.woff2",
  ]);
});

test("a clicked file belongs to this Chat and disappears from saved tab state", async () => {
  const path = "C:/Temp/review.txt";
  const target: WorkingFile = {
    kind: "file",
    title: "review.txt",
    path,
    [clickedPreview]: {
      id: 1,
      chatId: "current-chat",
      path,
      value: { kind: "text", text: "Private working notes" },
    },
  };
  const tab = { ...target, preview: true, key: path };
  const passive = vi
    .fn<ChatClient["previewLocalFile"]>()
    .mockRejectedValue(new ChatError("gone", "Missing"));
  const clicked = vi.fn<ChatClient["previewClickedFile"]>();
  const client = { previewLocalFile: passive, previewClickedFile: clicked };
  show(tab, client);
  expect(await screen.findByText("Private working notes")).toBeTruthy();
  expect(passive).not.toHaveBeenCalled();
  cleanup();
  const saved = JSON.stringify(tab);
  expect(saved).not.toContain("Private working notes");
  show(JSON.parse(saved) as OwnerTab, client);
  expect(await screen.findByText("File no longer available")).toBeTruthy();
  cleanup();
  show({ ...tab, path: "C:/Temp/changed.txt" }, client);
  expect(await screen.findByText("File no longer available")).toBeTruthy();
  expect(clicked).not.toHaveBeenCalled();
});

test("a device refusal explains why there is no file to preview", async () => {
  const path = "C:/Temp/NUL.txt";
  const target: WorkingFile = {
    kind: "file",
    title: "NUL.txt",
    path,
    [clickedPreview]: {
      id: 1,
      chatId: "current-chat",
      path,
      error: new ChatError("not_regular_file", "Device"),
    },
  };
  show({ ...target, preview: true, key: path }, {});
  expect(
    await screen.findByText("Only ordinary files can be previewed."),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: /retry/i })).toBeNull();
});

test.each(["src/old.txt", "./src/./old.txt", ".\\src\\old.txt"])(
  "a relative read of %s matches the file in the Chat folder without an edit report",
  async (readPath) => {
    const path = "C:\\project\\src\\old.txt";
    const at = "2027-01-01T12:00:00Z";
    const previewLocalFile = vi
      .fn<ChatClient["previewLocalFile"]>()
      .mockResolvedValue({
        kind: "text",
        text: "more recent",
        modified_ms: Date.parse(at) + 5000,
      });
    render(
      <ChatClientContext
        value={{ ...createMockChatClient(), previewLocalFile }}
      >
        <ChatFileStage
          chatId="current-chat"
          folder={"C:\\project"}
          tab={{
            kind: "file",
            key: path,
            path,
            title: "old.txt",
            preview: true,
          }}
          items={[
            {
              kind: "steps",
              id: "read",
              at,
              steps: [
                {
                  kind: "read",
                  target: readPath,
                  targets: [{ text: readPath }],
                  state: "done",
                },
              ],
            },
          ]}
        />
      </ChatClientContext>,
    );
    expect(
      await screen.findByText("Changed since the agent read it"),
    ).toBeTruthy();
  },
);

test("the comparison menu accepts an older commit by ID without accepting Git expressions", async () => {
  const user = userEvent.setup();
  const choices = [
    { id: "chat", label: "Whole Chat" },
    { id: "uncommitted", label: "Not committed" },
  ];
  const turnChanges = vi.fn(
    async (_chat: string, _tool: string | null, scope?: string) => ({
      files: [],
      commands: [],
      incomplete: false,
      choices,
      selected: scope ?? "chat",
    }),
  );
  show(
    {
      kind: "turn-changes",
      title: "Turn Changes",
      key: "changes",
      scope: "turn",
      toolId: "edit",
      preview: true,
    },
    { turnChanges },
  );
  fireEvent.keyDown(await screen.findByRole("button", { name: "Whole Chat" }), {
    key: "ArrowDown",
  });
  await user.click(
    await screen.findByRole("menuitem", { name: "Find commit…" }),
  );
  const input = await screen.findByRole("textbox", { name: "Commit ID" });
  await user.type(input, "HEAD~42");
  expect(screen.getByRole("button", { name: "Show changes" })).toHaveProperty(
    "disabled",
    true,
  );
  await user.clear(input);
  await user.type(input, "cf26407fd{Enter}");
  await waitFor(() =>
    expect(turnChanges).toHaveBeenCalledWith(
      "current-chat",
      "edit",
      "commit:cf26407fd",
    ),
  );
});

test("a changes tab selects the whole Chat without offering Git in a folder without it", async () => {
  const choices = [
    { id: "turn:edit", label: "This Turn" },
    { id: "turn:older", label: "Turn 1" },
    { id: "chat", label: "Whole Chat" },
  ];
  const turnChanges = vi.fn(
    async (_chat: string, _tool: string | null, scope?: string) => ({
      files:
        scope === "chat"
          ? [
              {
                path: "older.ts",
                paths: ["older.ts"],
                from: null,
                incomplete: false,
                diffs: [],
              },
            ]
          : [],
      commands: [],
      incomplete: false,
      choices,
      selected: scope ?? "turn:edit",
    }),
  );
  show(
    {
      kind: "turn-changes",
      title: "Turn Changes",
      key: "changes",
      scope: "turn",
      toolId: "edit",
      preview: true,
    },
    { turnChanges },
  );
  fireEvent.keyDown(await screen.findByRole("button", { name: "This Turn" }), {
    key: "ArrowDown",
  });
  expect(
    await screen.findByRole("menuitemradio", { name: "Turn 1" }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("menuitemradio", { name: "Not committed" }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Whole Chat" }));
  expect(await screen.findByRole("heading", { name: "older.ts" })).toBeTruthy();
});

test("live edits appear without reopening a folded file or returning to the initial jump", async () => {
  const scroll = vi.fn();
  const firstFile = {
    path: "edited.ts",
    paths: ["edited.ts"],
    from: null,
    incomplete: false,
    diffs: [],
  };
  const secondFile = {
    path: "later.ts",
    paths: ["later.ts"],
    from: null,
    incomplete: false,
    diffs: [],
  };
  const turnChanges = vi
    .fn<ChatClient["turnChanges"]>()
    .mockResolvedValueOnce({
      files: [firstFile],
      commands: [],
      incomplete: false,
    })
    .mockResolvedValue({
      files: [firstFile, secondFile],
      commands: [],
      incomplete: false,
    });
  show(
    {
      kind: "turn-changes",
      title: "Turn Changes",
      key: "changes",
      scope: "turn",
      toolId: "edit",
      path: "edited.ts",
      jumpId: 1,
      preview: true,
    },
    { turnChanges },
    true,
  );
  const heading = await screen.findByRole("heading", { name: "edited.ts" });
  heading.scrollIntoView = scroll;
  const fold = screen.getByRole("button", { name: "Fold edited.ts" });
  fold.focus();
  fireEvent.click(fold);
  expect(await screen.findByRole("heading", { name: "later.ts" })).toBeTruthy();
  const folded = screen.getByRole("button", { name: "Unfold edited.ts" });
  expect(folded.getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(folded);
  expect(scroll).not.toHaveBeenCalled();
});

test("a working file's missing state stays in its preview", async () => {
  show(
    {
      key: "file",
      kind: "file",
      title: "stall.ts",
      path: "src/stall.ts",
      preview: true,
    },
    {
      previewLocalFile: async () => {
        throw new ChatError("gone", "File no longer in this folder.");
      },
    },
  );
  expect(
    await screen.findByText("The original file was removed or moved."),
  ).toBeTruthy();
  expect(screen.queryByText(/couldn.t open/i)).toBeNull();
});

test("a local preview marks only matching recorded edits and opens their Turn", async () => {
  const open = vi.fn();
  const path = "src/old.txt";
  const at = "2027-01-01T12:00:00Z";
  const previewLocalFile = vi
    .fn<ChatClient["previewLocalFile"]>()
    .mockResolvedValue({
      kind: "text",
      text: "before\nkept\ndifferent",
      modified_ms: Date.parse(at) + 5000,
    });
  const turnChanges = vi.fn<ChatClient["turnChanges"]>().mockResolvedValue({
    commands: [],
    incomplete: false,
    files: [
      {
        path,
        paths: [path],
        from: null,
        incomplete: false,
        diffs: [
          {
            path,
            binary: false,
            hunks: [
              {
                old_start: 1,
                new_start: 1,
                old_count: 1,
                new_count: 3,
                lines: [
                  { kind: "context", text: "before" },
                  { kind: "add", text: "kept" },
                  { kind: "add", text: "replaced" },
                ],
              },
            ],
          },
        ],
      },
    ],
  });
  render(
    <ChatClientContext
      value={{ ...createMockChatClient(), previewLocalFile, turnChanges }}
    >
      <CurrentFileOpener value={open}>
        <ChatFileStage
          chatId="current-chat"
          tab={{
            kind: "file",
            key: path,
            path,
            title: "old.txt",
            preview: true,
          }}
          items={[
            {
              kind: "steps",
              id: "read",
              at,
              steps: [
                {
                  kind: "read",
                  target: path,
                  targets: [{ text: path }],
                  state: "done",
                },
              ],
            },
            {
              kind: "files",
              id: "change",
              turn_id: "a",
              at,
              state: "ended",
              files: [
                {
                  path,
                  open_path: "/work/" + path,
                  kind: "modified",
                  confirmed: true,
                  added_lines: 2,
                  removed_lines: 0,
                },
              ],
            },
          ]}
        />
      </CurrentFileOpener>
    </ChatClientContext>,
  );
  expect(
    await screen.findByText("Changed since the agent read it"),
  ).toBeTruthy();
  const kept = await screen.findByText("kept");
  await waitFor(() => expect(kept.closest("[data-chat-edit]")).toBeTruthy());
  expect(screen.getByText("different").closest("[data-chat-edit]")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Changes \+2/ }));
  expect(open.mock.calls[0]?.[0]).toMatchObject({
    kind: "turn-changes",
    toolId: "change",
    path: "/work/" + path,
  });
});

test("a scratch file refreshes by receipt and forgets the old content on loss", async () => {
  const path = "C:/Temp/review.txt";
  const file = {
    kind: "text" as const,
    text: "first",
    refresh_id: "only-this-file",
    refresh_version: 0,
    size: 5,
  };
  const target: WorkingFile = {
    kind: "file",
    title: "review.txt",
    path,
    [clickedPreview]: { id: 1, chatId: "current-chat", path, value: file },
  };
  const refreshFile = vi
    .fn<ChatClient["refreshFile"]>()
    .mockResolvedValueOnce({
      ...file,
      text: "second",
      size: 6,
      refresh_version: 1,
    })
    .mockRejectedValueOnce(new ChatError("gone", "Moved"));
  const previewClickedFile = vi.fn<ChatClient["previewClickedFile"]>();
  vi.useFakeTimers();
  try {
    await act(async () => {
      show(
        { ...target, key: path, preview: true },
        { refreshFile, previewClickedFile },
      );
    });
    expect(screen.getByText("first")).toBeTruthy();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1500);
    });
    expect(refreshFile).toHaveBeenCalledWith(
      "current-chat",
      "only-this-file",
      undefined,
      0,
    );
    expect(screen.getByText("second")).toBeTruthy();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3000);
    });
    expect(screen.getByText("File no longer available")).toBeTruthy();
    expect(screen.queryByText("second")).toBeNull();
    expect(refreshFile).toHaveBeenCalledTimes(2);
    expect(refreshFile).toHaveBeenLastCalledWith(
      "current-chat",
      "only-this-file",
      undefined,
      1,
    );
    expect(previewClickedFile).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

test("a working source file marks the requested line and highlights code", async () => {
  const target = "const requested = 42;";
  const text = Array.from({ length: 18 }, (_, index) =>
    index === 14 ? target : "// Other line",
  ).join("\n");
  show(
    {
      key: "file",
      kind: "file",
      title: "stall.ts",
      path: "src/stall.ts",
      line: 15,
      jumpId: 1,
      preview: true,
    },
    { previewLocalFile: async () => ({ kind: "text", text }) },
  );
  await waitFor(() =>
    expect(
      document.querySelector('[aria-current="location"]')?.textContent,
    ).toBe(target),
  );
  expect(
    (await screen.findByText("const")).classList.contains("hljs-keyword"),
  ).toBe(true);
});

test("a working Markdown file has a passive page and a source view", async () => {
  const text = "# Results\n\n![Remote chart](https://example.test/chart.png)";
  show(
    {
      key: "file",
      kind: "file",
      title: "readme.md",
      path: "readme.md",
      preview: true,
    },
    { previewLocalFile: async () => ({ kind: "text", text }) },
  );
  expect(await screen.findByRole("heading", { name: "Results" })).toBeTruthy();
  expect(screen.queryByRole("img", { name: "Remote chart" })).toBeNull();
  expect(
    screen.getByRole("link", { name: "Remote chart" }).getAttribute("href"),
  ).toBe("https://example.test/chart.png");
  const source = screen.getByRole("button", { name: "Source" });
  expect(source.closest(".view-bar")).toBeTruthy();
  fireEvent.click(source);
  expect(await screen.findByText("# Results")).toBeTruthy();
  const page = screen.getByRole("button", { name: "Page" });
  expect(page.closest(".view-bar")).toBeTruthy();
  fireEvent.click(page);
  expect(await screen.findByRole("heading", { name: "Results" })).toBeTruthy();
});

test("working HTML switches between a sandboxed page and its source", async () => {
  const livePreview = vi.spyOn(attachments, "openHtmlPreview");
  const text =
    '<h1>Report</h1><script>window.open("https://example.test")</script>';
  show(
    {
      key: "file",
      kind: "file",
      title: "report.html",
      path: "report.html",
      preview: true,
    },
    { previewLocalFile: async () => ({ kind: "html", text }) },
  );
  const report = await screen.findByLabelText("Report: report.html");
  expect(report.getAttribute("sandbox")).toBe("");
  expect(report.getAttribute("srcdoc")).toContain("default-src 'none'");
  expect(report.getAttribute("srcdoc")).not.toContain("window.open");
  expect(livePreview).not.toHaveBeenCalled();
  const source = screen.getByRole("button", { name: "Source" });
  source.focus();
  fireEvent.click(source);
  expect(screen.queryByLabelText("Report: report.html")).toBeNull();
  expect(
    (await screen.findByRole("document", { name: "Text of report.html" }))
      .textContent,
  ).toContain(text);
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Source" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Page" }));
  expect(await screen.findByLabelText("Report: report.html")).toBeTruthy();
});

test("working CSV offers the table and the original text", async () => {
  show(
    {
      key: "file",
      kind: "file",
      title: "orders.csv",
      path: "orders.csv",
      preview: true,
    },
    {
      previewLocalFile: async () => ({
        kind: "csv",
        text: 'SKU,Units\n"A, B",42',
      }),
    },
  );
  expect(
    await screen.findByRole("columnheader", { name: "Units" }),
  ).toBeTruthy();
  expect(screen.getByRole("cell", { name: "A, B" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Text" }));
  expect(screen.queryByRole("table")).toBeNull();
  expect(
    (await screen.findByRole("document", { name: "Text of orders.csv" }))
      .textContent,
  ).toContain('"A, B",42');
  fireEvent.click(screen.getByRole("button", { name: "Table" }));
  expect(await screen.findByRole("table")).toBeTruthy();
});

test("the local preview bridge decodes PDF bytes and validates workbook data", () => {
  const pdf = localFilePreviewSchema.parse({
    kind: "pdf",
    data_base64: "JVBERi0xLjcK",
    refresh_id: "pdf-receipt",
    size: 9,
    modified_ms: 1000,
  });
  expect(pdf).toMatchObject({
    refresh_id: "pdf-receipt",
    size: 9,
    modified_ms: 1000,
  });
  expect(pdf.kind === "pdf" && new TextDecoder().decode(pdf.bytes)).toBe(
    "%PDF-1.7\n",
  );
  expect(
    localFilePreviewSchema.safeParse({
      kind: "spreadsheet",
      content: { kind: "workbook", sheets: [{ name: "Bad" }] },
    }).success,
  ).toBe(false);
});

test("sent CSV opens as a table and switches to the original text", async () => {
  const file = { id: "a1", name: "orders.csv", media_type: "text/csv" };
  show(
    { key: "1", kind: "sent", title: file.name, file, preview: false },
    {
      attachmentPreview: async () => ({
        kind: "view",
        view: { kind: "csv", text: "Item,Count\nPears,12" },
      }),
    },
  );

  expect(
    (await screen.findByRole("button", { name: "Table" })).getAttribute(
      "aria-pressed",
    ),
  ).toBe("true");
  expect(screen.getByText("Pears")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Text" }));
  expect(
    screen.getByRole("document", { name: "Text of orders.csv" }).textContent,
  ).toContain("Pears,12");
});

test("sent HTML opens as a static sandboxed snapshot and can be exported", async () => {
  const livePreview = vi.spyOn(attachments, "openHtmlPreview");
  const file = { id: "a1", name: "report.html", media_type: "text/html" };
  const attachmentPreview = vi
    .fn<ChatClient["attachmentPreview"]>()
    .mockResolvedValue({
      kind: "html",
      text: '<h1>Result</h1><script>window.open("https://example.test")</script>',
    });
  const exportAttachment = vi
    .fn<ChatClient["exportAttachment"]>()
    .mockResolvedValue(undefined);
  show(
    { key: "1", kind: "sent", title: file.name, file, preview: false },
    { attachmentPreview, exportAttachment },
  );
  const report = await screen.findByLabelText("Report: report.html");
  expect(livePreview).not.toHaveBeenCalled();
  expect(report.getAttribute("sandbox")).toBe("");
  expect(report.getAttribute("srcdoc")).toContain("<h1>Result</h1>");
  expect(report.getAttribute("srcdoc")).not.toContain("window.open");
  expect(attachmentPreview).toHaveBeenCalledExactlyOnceWith(
    "current-chat",
    "a1",
  );
  fireEvent.click(screen.getByRole("button", { name: "Export…" }));
  expect(exportAttachment).toHaveBeenCalledExactlyOnceWith(
    "current-chat",
    file,
  );
  const toolbar = document.querySelector<HTMLElement>(".file-stage-toolbar")!;
  expect(toolbar).toBeTruthy();
  expect(toolbar.querySelector(".file-stage-path-base")?.textContent).toBe(
    "report.html",
  );
});

test.each([
  {
    kind: "local_snapshot" as const,
    directory: "src/auth/",
    basename: "session.ts",
  },
  {
    kind: "external_reference" as const,
    directory: undefined,
    basename: "Google Drive · session.ts",
  },
])(
  "a $kind toolbar shows the file’s location and offers Open externally",
  async ({ kind, directory, basename }) => {
    vi.spyOn(attachments, "workspaceId").mockResolvedValue("ws-1");
    vi.spyOn(attachments, "preview").mockResolvedValue({
      attachment: {
        id: "att-1",
        display_name: "session.ts",
        original_filename: "src/auth/session.ts",
        size_bytes: 120,
        kind,
        locator: "opaque-account/opaque-file",
      },
      status: "unsupported",
      media_type: null,
      message: null,
      can_open: true,
      text: { total_bytes: 28, shown_bytes: 28, partial: false },
      usage: { total: 0, entries: [], legacy_drafts_pending: false },
    });
    vi.spyOn(attachments, "text").mockResolvedValue(
      "export const session = true;",
    );
    vi.spyOn(syncReview, "availability").mockResolvedValue([
      { id: "att-1", state: "downloaded", progress: null },
    ]);
    const openSpy = vi.spyOn(attachments, "open").mockResolvedValue(undefined);
    show(
      {
        key: "att-1",
        kind: "attachment",
        title: "session.ts",
        target: { id: "att-1" },
        preview: true,
      },
      {},
    );
    await userEvent.click(
      await screen.findByRole("button", {
        name: "File actions",
      }),
    );
    const openBtn = await screen.findByRole("menuitem", {
      name: "Open externally",
    });
    const toolbar = document.querySelector<HTMLElement>(".file-stage-toolbar")!;
    expect(toolbar).toBeTruthy();
    expect(toolbar.querySelector(".file-stage-meta")?.textContent).toBe(
      "120 B",
    );
    expect(toolbar.querySelector(".file-stage-path-dir")?.textContent).toBe(
      directory,
    );
    expect(toolbar.querySelector(".file-stage-path-base")?.textContent).toBe(
      basename,
    );
    fireEvent.click(openBtn);
    expect(openSpy).toHaveBeenCalledExactlyOnceWith("att-1");
  },
);

test("one row counts the unchanged lines before and between changes", async () => {
  const added = (old_start: number, new_start: number, text: string) => ({
    old_start,
    old_count: 0,
    new_start,
    new_count: 1,
    lines: [{ kind: "add" as const, text }],
  });
  const fileDiff = vi.fn<ChatClient["fileDiff"]>().mockResolvedValue({
    path: "src/app.ts",
    binary: false,
    hunks: [added(0, 1, "first"), added(1, 3, "second"), added(41, 44, "last")],
  });
  show(
    {
      key: "1",
      kind: "diff",
      title: "app.ts",
      path: "src/app.ts",
      toolId: "tool-edit",
      preview: false,
    },
    { fileDiff },
  );
  await screen.findByText("40 unchanged lines");
  const rows = [...document.querySelectorAll(".diff-hunk-header")];
  expect(rows.map((row) => row.textContent)).toEqual([
    "1 unchanged line",
    "40 unchanged lines",
  ]);
});

test("a changed file displays an in-app unified diff with external open secondary", async () => {
  const fileDiff = vi.fn<ChatClient["fileDiff"]>().mockResolvedValue({
    path: "src/app.ts",
    binary: false,
    hunks: [
      {
        old_start: 12,
        old_count: 1,
        new_start: 12,
        new_count: 1,
        lines: [
          { kind: "remove", text: "const old = 1;" },
          { kind: "add", text: "const updated = 2;" },
        ],
      },
    ],
  });
  const openFile = vi.fn<ChatClient["openFile"]>().mockResolvedValue(undefined);
  show(
    {
      key: "1",
      kind: "diff",
      title: "app.ts",
      path: "src/app.ts",
      toolId: "tool-edit",
      preview: false,
    },
    { fileDiff, openFile },
  );
  expect(await screen.findByText("11 unchanged lines")).toBeTruthy();
  const diff = screen.getByRole("region", {
    name: "Unified diff for src/app.ts",
  });
  expect(screen.getByText("Added lines 1, removed lines 1")).toBeTruthy();
  expect(diff.textContent).not.toContain("--- a/src/app.ts");
  expect(diff.textContent).toContain("+const updated = 2;");
  await waitFor(() => {
    expect(
      diff.querySelector("[data-kind=add] .hljs-keyword")?.textContent,
    ).toBe("const");
    expect(
      diff.querySelector("[data-kind=add] .hljs-number")?.textContent,
    ).toBe("2");
  });
  expect(fileDiff).toHaveBeenCalledExactlyOnceWith(
    "current-chat",
    "src/app.ts",
    "tool-edit",
  );
  expect(openFile).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Open externally" }));
  expect(openFile).toHaveBeenCalledExactlyOnceWith(
    "current-chat",
    "src/app.ts",
  );
});

test("reports a failed full command-output read and retries it", async () => {
  const stepOutput = vi
    .fn<ChatClient["stepOutput"]>()
    .mockRejectedValueOnce(new Error("The command log could not be read."))
    .mockResolvedValueOnce("line from the start\nlast line");
  show(
    {
      key: "1",
      kind: "output",
      id: "run",
      title: "Build output",
      toolId: "tool-run",
      output: { command: "npm run build", text: "last line", wrap: false },
      preview: false,
    },
    { stepOutput },
  );
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  const output = await screen.findByRole("region", {
    name: "Output of npm run build",
  });
  expect(output.textContent).toContain("line from the start");
});

test("marks and scrolls to target diff line across hunks and re-scrolls on repeated jumpId", async () => {
  const scrollIntoView = vi.fn();
  Element.prototype.scrollIntoView = scrollIntoView;

  const fileDiff = vi.fn<ChatClient["fileDiff"]>().mockResolvedValue({
    path: "src/app.ts",
    binary: false,
    hunks: [
      {
        old_start: 10,
        old_count: 3,
        new_start: 10,
        new_count: 3,
        lines: [
          { kind: "context", text: "const a = 1;" },
          { kind: "remove", text: "const oldVal = 2;" },
          { kind: "add", text: "const newVal = 2;" },
          { kind: "context", text: "const b = 3;" },
        ],
      },
      {
        old_start: 20,
        old_count: 2,
        new_start: 20,
        new_count: 1,
        lines: [
          { kind: "remove", text: "const removedOnly = true;" },
          { kind: "context", text: "return newVal;" },
        ],
      },
    ],
  });

  const { rerender } = render(
    <ChatClientContext value={{ ...createMockChatClient(), fileDiff }}>
      <ChatFileStage
        chatId="current-chat"
        tab={{
          key: "1",
          kind: "diff",
          title: "app.ts",
          path: "src/app.ts",
          line: 11,
          jumpId: 1,
          preview: false,
        }}
      />
    </ChatClientContext>,
  );

  await screen.findByText("9 unchanged lines");
  const diff = screen.getByRole("region", {
    name: "Unified diff for src/app.ts",
  });
  const lines = [...diff.querySelectorAll<HTMLElement>("[data-line]")];
  expect(lines.map((el) => [el.dataset.kind, el.dataset.line])).toEqual([
    ["context", "10"],
    ["remove", "11"],
    ["add", "11"],
    ["context", "12"],
    ["remove", "20"],
    ["context", "20"],
  ]);

  // Prefers newLine === 11 on non-remove over the removed line at oldLine === 11.
  const targets1 = [
    ...diff.querySelectorAll<HTMLElement>("[data-target-line]"),
  ];
  expect(targets1).toHaveLength(1);
  expect(targets1[0]?.dataset.kind).toBe("add");
  expect(targets1[0]?.className).toContain("data-[target-line]:bg-accent");
  await waitFor(() =>
    expect(scrollIntoView).toHaveBeenCalledWith({ block: "center" }),
  );
  expect(scrollIntoView).toHaveBeenCalledTimes(1);

  // Repeated jump with new jumpId re-scrolls, and falls back to oldLine on removed-only line.
  rerender(
    <ChatClientContext value={{ ...createMockChatClient(), fileDiff }}>
      <ChatFileStage
        chatId="current-chat"
        tab={{
          key: "1",
          kind: "diff",
          title: "app.ts",
          path: "src/app.ts",
          line: 20,
          jumpId: 2,
          preview: false,
        }}
      />
    </ChatClientContext>,
  );
  await waitFor(() => expect(scrollIntoView).toHaveBeenCalledTimes(2));
  const targets2 = [
    ...diff.querySelectorAll<HTMLElement>("[data-target-line]"),
  ];
  expect(targets2).toHaveLength(1);
  expect(targets2[0]?.dataset.line).toBe("20");
  // Line 20 has context newLine === 20 AND remove oldLine === 20; prefers non-remove newLine === 20.
  expect(targets2[0]?.dataset.kind).toBe("context");
});

test("falls back to oldLine when targetLine only exists on a removed line", async () => {
  const scrollIntoView = vi.fn();
  Element.prototype.scrollIntoView = scrollIntoView;

  const fileDiff = vi.fn<ChatClient["fileDiff"]>().mockResolvedValue({
    path: "src/old.ts",
    binary: false,
    hunks: [
      {
        old_start: 5,
        old_count: 2,
        new_start: 5,
        new_count: 1,
        lines: [
          { kind: "context", text: "const keep = 1;" },
          { kind: "remove", text: "const gone = 2;" },
        ],
      },
    ],
  });

  render(
    <ChatClientContext value={{ ...createMockChatClient(), fileDiff }}>
      <ChatFileStage
        chatId="current-chat"
        tab={{
          key: "1",
          kind: "diff",
          title: "old.ts",
          path: "src/old.ts",
          line: 6,
          jumpId: 1,
          preview: false,
        }}
      />
    </ChatClientContext>,
  );

  await screen.findByText("4 unchanged lines");
  const target = document.querySelector<HTMLElement>("[data-target-line]");
  expect(target?.dataset.kind).toBe("remove");
  expect(target?.dataset.line).toBe("6");
  await waitFor(() =>
    expect(scrollIntoView).toHaveBeenCalledWith({ block: "center" }),
  );
});

test("the inspector diff shows line numbers and keeps added and removed lines separately reviewable", async () => {
  const sampleDiff = {
    path: "src/storage.rs",
    binary: false,
    revision: "storage changes",
    hunks: [
      {
        old_start: 41,
        old_count: 2,
        new_start: 41,
        new_count: 2,
        lines: [
          { kind: "context" as const, text: "let conn = open()?;" },
          { kind: "remove" as const, text: "conn.execute(old_sql);" },
          {
            kind: "add" as const,
            text: "conn.execute_batch(new_sql).unwrap();",
          },
        ],
      },
    ],
  };

  const { unmount } = render(<InlineDiffView diff={sampleDiff} />);
  expect(
    screen.queryByRole("button", { name: /Add review comment/i }),
  ).toBeNull();
  expect(screen.queryByText("41", { exact: true })).toBeNull();
  unmount();

  const fileDiff = vi
    .fn<ChatClient["fileDiff"]>()
    .mockResolvedValue(sampleDiff);
  show(
    {
      key: "diff-storage",
      kind: "diff",
      title: "storage.rs",
      path: "src/storage.rs",
      preview: false,
    },
    { fileDiff },
  );

  const addLine42 = await screen.findByRole("button", {
    name: "Add review comment on line 42",
  });
  const addRemovedLine42 = screen.getByRole("button", {
    name: "Add review comment on line 42 (removed)",
  });
  expect(
    addLine42.parentElement?.querySelector(".diff-line-number")?.textContent,
  ).toBe("42");
  expect(
    addRemovedLine42.parentElement?.querySelector(".diff-line-number")
      ?.textContent,
  ).toBe("42");
  expect(
    screen.getByRole("button", { name: "Add review comment on line 41" }),
  ).toBeTruthy();

  // Open inline draft beneath line 42 (new).
  fireEvent.click(addLine42);
  const draft = document.querySelector<HTMLElement>(".diff-comment-draft")!;
  expect(draft).toBeTruthy();
  const textarea = screen.getByRole("textbox", {
    name: "Review comment for line 42",
  }) as HTMLTextAreaElement;
  expect(document.activeElement).toBe(textarea);

  const addButton = screen.getByRole("button", {
    name: "Add to chat",
  }) as HTMLButtonElement;
  expect(addButton.disabled).toBe(true);

  fireEvent.change(textarea, {
    target: { value: "Return the SQLite error with context." },
  });
  expect(addButton.disabled).toBe(false);
  fireEvent.click(addButton);

  expect(document.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(addLine42);

  // Each side keeps its own line text and stable coordinate in the draft.
  fireEvent.click(addRemovedLine42);
  const removedTextarea = screen.getByRole("textbox", {
    name: "Review comment for line 42 (removed)",
  });
  fireEvent.change(removedTextarea, {
    target: { value: "Confirm old_sql is unused." },
  });
  fireEvent.click(screen.getByRole("button", { name: "Add to chat" }));
  expect(
    quoteDraft("current-chat").map(({ source, text }) => [source, text]),
  ).toEqual([
    ["src/storage.rs:42", "Return the SQLite error with context."],
    ["src/storage.rs:42 (before)", "Confirm old_sql is unused."],
  ]);
});

test("InlineDiffView supports one-click Quote in composer without typing a comment and isolates Escape to the draft", async () => {
  const parentKeyDown = vi.fn();
  const fileDiff = vi.fn<ChatClient["fileDiff"]>().mockResolvedValue({
    path: "src/app.ts",
    binary: false,
    revision: "boot changes",
    hunks: [
      {
        old_start: 8,
        old_count: 1,
        new_start: 8,
        new_count: 2,
        lines: [
          { kind: "context" as const, text: "export function boot() {" },
          { kind: "add" as const, text: "  return initSqlite();" },
        ],
      },
    ],
  });

  render(
    <div onKeyDown={parentKeyDown}>
      <ChatClientContext value={{ ...createMockChatClient(), fileDiff }}>
        <ChatFileStage
          chatId="current-chat"
          tab={{
            key: "diff-app",
            kind: "diff",
            title: "app.ts",
            path: "src/app.ts",
            preview: false,
          }}
        />
      </ChatClientContext>
    </div>,
  );

  const addLine9 = await screen.findByRole("button", {
    name: "Add review comment on line 9",
  });
  fireEvent.click(addLine9);

  // Escape inside .diff-comment-draft dismisses only the draft and restores focus to +.
  const textarea = screen.getByRole("textbox", {
    name: "Review comment for line 9",
  });
  fireEvent.keyDown(textarea, { key: "Escape" });
  expect(parentKeyDown).not.toHaveBeenCalled();
  expect(document.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(addLine9);

  // One-click Quote in composer works even with an empty draft body.
  fireEvent.click(addLine9);
  fireEvent.click(screen.getByRole("button", { name: "Quote in composer" }));
  expect(document.querySelector(".diff-comment-draft")).toBeNull();
  expect(quoteDraft("current-chat")).toHaveLength(1);
  expect(quoteDraft("current-chat")[0]).toMatchObject({
    source: "src/app.ts:9",
    text: "  return initSqlite();",
    record: null,
  });
});

test("a typed line comment survives reopening the diff pane only for its Chat client", () => {
  const diff = {
    path: "src/checkout/retry.ts",
    binary: false,
    revision: "retry changes",
    hunks: [
      {
        old_start: 20,
        old_count: 1,
        new_start: 20,
        new_count: 1,
        lines: [
          { kind: "remove" as const, text: "charge(retryKey)" },
          { kind: "add" as const, text: "charge(originalKey)" },
        ],
      },
    ],
  };
  const pane = (client: ChatClient) => (
    <ChatClientContext.Provider value={client}>
      <InlineDiffView chatId="current-chat" diff={diff} />
    </ChatClientContext.Provider>
  );
  const owner = createMockChatClient();
  const { unmount } = render(pane(owner));
  fireEvent.click(
    screen.getByRole("button", {
      name: "Add review comment on line 20",
    }),
  );
  fireEvent.change(
    screen.getByRole("textbox", {
      name: "Review comment for line 20",
    }),
    { target: { value: "Keep the original payment key." } },
  );
  unmount();

  const other = render(pane(createMockChatClient()));
  expect(screen.queryByRole("textbox")).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: "Add review comment on line 20" }),
  );
  expect(screen.getByRole("textbox")).toHaveProperty("value", "");
  other.unmount();

  const reopened = render(pane(owner));
  expect(
    screen.getByRole("textbox", {
      name: "Review comment for line 20",
    }),
  ).toHaveProperty("value", "Keep the original payment key.");
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  reopened.unmount();
  render(pane(owner));
  expect(screen.queryByRole("textbox")).toBeNull();
});

test("a changed diff keeps an unsent comment recoverable without adopting the replacement line", () => {
  const client = createMockChatClient();
  function pane(line: string, inserted = false) {
    return (
      <ChatClientContext.Provider value={client}>
        <div className="chat-inspector">
          <InlineDiffView
            chatId="current-chat"
            diff={{
              path: "src/checkout/retry.ts",
              binary: false,
              revision: `${line}:${inserted}`,
              hunks: [
                {
                  old_start: 20,
                  new_start: 20,
                  old_count: 0,
                  new_count: inserted ? 2 : 1,
                  lines: inserted
                    ? [
                        { kind: "add", text: line },
                        { kind: "add", text: line },
                      ]
                    : [{ kind: "add", text: line }],
                },
              ],
            }}
          />
        </div>
      </ChatClientContext.Provider>
    );
  }
  const view = render(pane("original"));
  const gutter = () =>
    screen.getByRole("button", { name: "Add review comment on line 20" });
  fireEvent.click(gutter());
  fireEvent.change(screen.getByRole("textbox"), {
    target: { value: "Keep this comment." },
  });
  view.unmount();

  const reopened = render(pane("replacement"));
  const escape = new Event("ticketd:inspector-escape", { cancelable: true });
  fireEvent(
    screen.getByRole("region", { name: /Unified diff/ }).parentElement!,
    escape,
  );
  expect(escape.defaultPrevented).toBe(false);
  fireEvent.click(gutter());
  expect(
    screen.queryByRole("textbox", { name: "Review comment for line 20" }),
  ).toBeNull();
  expect(
    screen.getByRole("textbox", { name: "Unsent review comment" }),
  ).toHaveProperty("value", "Keep this comment.");
  expect(screen.queryByRole("button", { name: "Add to chat" })).toBeNull();

  reopened.rerender(pane("original", true));
  expect(
    screen.getByRole("textbox", { name: "Unsent review comment" }),
  ).toHaveProperty("value", "Keep this comment.");

  reopened.rerender(pane("original"));
  expect(
    screen.getByRole("textbox", { name: "Review comment for line 20" }),
  ).toHaveProperty("value", "Keep this comment.");
});

test.each([
  { state: "binary", patch: { binary: true } },
  { state: "missing baseline", patch: { baseline_missing: true } },
  { state: "empty", patch: { hunks: [] } },
])(
  "discarding a detached comment after a $state refresh focuses the same diff",
  ({ patch }) => {
    const client = createMockChatClient();
    const diff = {
      path: "retry.ts",
      binary: false,
      revision: "retry changes",
      hunks: [
        {
          old_start: 1,
          old_count: 0,
          new_start: 1,
          new_count: 1,
          lines: [{ kind: "add" as const, text: "Retry this call." }],
        },
      ],
    };
    const pane = (value: typeof diff & { baseline_missing?: boolean }) => (
      <ChatClientContext.Provider value={client}>
        <InlineDiffView chatId="current-chat" diff={value} />
      </ChatClientContext.Provider>
    );
    const view = render(pane(diff));
    const region = screen.getByRole("region", {
      name: "Unified diff for retry.ts",
    });
    fireEvent.click(
      screen.getByRole("button", { name: "Add review comment on line 1" }),
    );
    fireEvent.change(screen.getByRole("textbox"), {
      target: { value: "Unsaved comment." },
    });
    view.rerender(pane({ ...diff, ...patch }));
    const discard = screen.getByRole("button", { name: "Discard draft" });
    discard.focus();
    fireEvent.click(discard);
    expect(document.activeElement).toBe(region);
    expect(
      screen.getByRole("region", { name: "Unified diff for retry.ts" }),
    ).toBe(region);
  },
);

test("DiffStage re-fetches fileDiff immediately when a git commit is recorded", async () => {
  const fileDiff = vi
    .fn<ChatClient["fileDiff"]>()
    .mockResolvedValueOnce({
      path: "src/app.ts",
      binary: false,
      hunks: [
        {
          old_start: 1,
          old_count: 1,
          new_start: 1,
          new_count: 2,
          lines: [
            { kind: "context", text: "export const a = 1;" },
            { kind: "add", text: "export const b = 2;" },
          ],
        },
      ],
    })
    .mockResolvedValueOnce({
      path: "src/app.ts",
      binary: false,
      hunks: [],
    });
  const client = { ...createMockChatClient(), fileDiff };

  render(
    <ChatClientContext value={client}>
      <ChatFileStage
        chatId="current-chat"
        tab={{
          key: "diff-app",
          kind: "diff",
          title: "app.ts",
          path: "src/app.ts",
          preview: false,
        }}
      />
    </ChatClientContext>,
  );

  await screen.findByRole("region", { name: /^Unified diff for/ });
  expect(fileDiff).toHaveBeenCalledTimes(1);

  act(() => {
    recordChatGitCommit(client, "current-chat", {
      sha: "a4f0001000000000000000000000000000000000",
      short_sha: "a4f0001",
      summary: "feat: commit app.ts",
      files_changed: 1,
      added: 1,
      removed: 0,
      status: {
        is_git_repo: true,
        branch: "main",
        detached: false,
        ahead: 1,
        behind: 0,
        dirty_count: 0,
        staged_count: 0,
        dirty_added: 0,
        dirty_removed: 0,
        pr_url: null,
      },
    });
  });

  await waitFor(() => {
    expect(fileDiff).toHaveBeenCalledTimes(2);
  });
  await screen.findByText("No textual changes to show.");
});

test("a ZIP opens a member in place and Tab focus returns to the member from the archive name", async () => {
  const archiveId = "a".repeat(32);
  const previewArchiveEntry = vi
    .fn<ChatClient["previewArchiveEntry"]>()
    .mockResolvedValue({
      kind: "text",
      text: "The archived report",
    });
  show(
    {
      key: "file",
      kind: "file",
      title: "reports.zip",
      path: "reports.zip",
      preview: true,
    },
    {
      previewLocalFile: async () => ({
        kind: "archive",
        archive_id: archiveId,
        entries: [
          { path: "folder/report.txt", size: 19, modified_date: "2026-12-07" },
        ],
      }),
      previewArchiveEntry,
    },
  );
  const member = await screen.findByRole("button", {
    name: /folder\/report.txt/,
  });
  expect(member.querySelector("time")?.dateTime).toBe("2026-12-07");
  await userEvent.click(member);
  expect(await screen.findByText("The archived report")).toBeTruthy();
  expect(previewArchiveEntry).toHaveBeenCalledExactlyOnceWith(
    "current-chat",
    archiveId,
    "folder/report.txt",
  );
  const back = screen.getByRole("button", { name: "reports.zip" });
  expect(document.activeElement).toBe(back);
  await userEvent.keyboard("{Enter}");
  expect(document.activeElement).toBe(
    await screen.findByRole("button", { name: /folder\/report.txt/ }),
  );
});

test("a Word document shows inert page content and its accessible picture", async () => {
  show(
    {
      key: "file",
      kind: "file",
      title: "report.docx",
      path: "report.docx",
      preview: true,
    },
    {
      previewLocalFile: async () => ({
        kind: "word",
        page: {
          pictures: ["data:image/png;base64,AA=="],
          blocks: [
            {
              kind: "paragraph",
              heading: 1,
              content: [{ kind: "text", text: "Summary" }],
            },
            {
              kind: "list",
              ordered: false,
              items: [[{ kind: "text", text: "Verify the result" }]],
            },
            { kind: "table", rows: [[[{ kind: "text", text: "2" }]]] },
            {
              kind: "paragraph",
              heading: 0,
              content: [{ kind: "picture", index: 0, alt: "Diagram" }],
            },
            {
              kind: "paragraph",
              heading: 0,
              content: [{ kind: "text", text: "<script>bad()</script>" }],
            },
          ],
        },
      }),
    },
  );
  expect(await screen.findByRole("heading", { name: "Summary" })).toBeTruthy();
  expect(screen.getByRole("listitem").textContent).toBe("Verify the result");
  expect(screen.getByRole("cell", { name: "2" })).toBeTruthy();
  expect(screen.getByRole("img", { name: "Diagram" }).getAttribute("src")).toBe(
    "data:image/png;base64,AA==",
  );
  expect(screen.getByText("<script>bad()</script>")).toBeTruthy();
  expect(document.querySelector("script")).toBeNull();
});

test.each(["csv", "xlsx"])(
  "keyboard marks working %s cells for a Chat draft",
  async (extension) => {
    const user = userEvent.setup();
    const filename = `orders.${extension}`;
    const tab = {
      kind: "file",
      key: "orders",
      title: filename,
      path: filename,
      preview: true,
    } as const;
    show(tab, {
      previewLocalFile: async () =>
        extension === "csv"
          ? {
              kind: "csv",
              text: "Name,Units,Price\nPears,12,8\nOranges,7,4",
              revision: "orders-revision",
            }
          : {
              kind: "spreadsheet",
              content: {
                kind: "workbook",
                sheets: [
                  {
                    id: 1,
                    name: "Orders",
                    rows: [
                      ["Name", "Units", "Price"],
                      ["Pears", "12", "8"],
                      ["Oranges", "7", "4"],
                    ],
                    truncated: false,
                    drawings: false,
                  },
                ],
              },
              revision: "orders-revision",
            },
    });
    (await screen.findByRole("gridcell", { name: "A1, Name" })).focus();
    await user.keyboard(
      "{ArrowRight}{ArrowDown}{Shift>}{ArrowRight}{ArrowDown}{/Shift}",
    );
    const add = screen.getByRole("button", { name: "Comment on B2:C3" });
    add.focus();
    await user.keyboard("{Enter}");
    await user.type(
      screen.getByRole("textbox", { name: "Comment on B2:C3" }),
      "Check these prices",
    );
    await user.keyboard("{Enter}");
    expect(quoteDraft("current-chat")).toEqual([
      expect.objectContaining({
        source: expect.stringContaining("B2:C3"),
        text: "Check these prices",
      }),
    ]);
  },
);

test.each(["html", "docx"])(
  "selected %s words keep their text in the draft",
  async (extension) => {
    const user = userEvent.setup();
    const filename = `report.${extension}`;
    show(
      {
        kind: "file",
        key: "report",
        title: filename,
        path: filename,
        preview: true,
      },
      {
        previewLocalFile: async () =>
          extension === "html"
            ? {
                kind: "html",
                text: "<h1>Change this heading</h1><script>Hidden code</script>",
                revision: "report-revision",
              }
            : {
                kind: "word",
                page: {
                  blocks: [
                    {
                      kind: "paragraph",
                      heading: 1,
                      content: [{ kind: "text", text: "Change this heading" }],
                    },
                  ],
                  pictures: [],
                },
                revision: "report-revision",
              },
      },
    );
    await user.click(
      await screen.findByRole("button", { name: "Select words" }),
    );
    const words = screen.getByRole<HTMLTextAreaElement>("textbox", {
      name: `Words in ${filename}`,
    });
    expect(words.value.trim()).toBe("Change this heading");
    words.setSelectionRange(0, 11);
    fireEvent.select(words);
    await user.click(
      screen.getByRole("button", { name: "Comment on selected words" }),
    );
    const comment = screen.getByRole("textbox", {
      name: "Comment on selected words",
    });
    await user.type(comment, "Use clearer words");
    await user.keyboard("{Enter}");
    expect(quoteDraft("current-chat")).toEqual([
      expect.objectContaining({
        text: "Use clearer words",
        selection: expect.objectContaining({
          source: {
            kind: "file",
            path: filename,
            revision: "report-revision",
          },
          location: { kind: "words", page: null, start: 0, end: 11 },
          excerpt: "Change this",
        }),
      }),
    ]);
  },
);

test.each(["csv", "docx"])(
  "a managed %s selection stays bound to the viewed File revision",
  async (extension) => {
    const csv = extension === "csv";
    const filename = `orders.${extension}`;
    const file = {
      id: "managed-order",
      kind: "local_snapshot" as const,
      locator: "checked/first",
      display_name: filename,
      original_filename: filename,
      size_bytes: 48,
    };
    const facts = {
      attachment: file,
      status: "unsupported" as const,
      media_type: null,
      message: null,
      can_open: true,
      usage: { total: 0, entries: [], legacy_drafts_pending: false },
    };
    vi.spyOn(attachments, "workspaceId").mockResolvedValue("managed-workspace");
    const preview = vi.spyOn(attachments, "preview").mockResolvedValue(facts);
    vi.spyOn(syncReview, "availability").mockResolvedValue([
      { id: file.id, state: "downloaded", progress: null },
    ]);
    const invoke = vi.fn(async (command) => {
      if (command !== "attachment_file_view") return null;
      return {
        view: csv
          ? { kind: "csv", text: "Name,Price\nOranges,4" }
          : {
              kind: "word",
              page: {
                pictures: [],
                blocks: [
                  {
                    kind: "paragraph",
                    heading: 1,
                    content: [{ kind: "text", text: "Order details" }],
                  },
                ],
              },
            },
      };
    });
    vi.stubGlobal("__TAURI_INTERNALS__", { invoke });
    show(
      {
        kind: "attachment",
        key: file.id,
        title: filename,
        target: { id: file.id },
        preview: true,
      },
      {},
    );
    const user = userEvent.setup();
    const label = csv ? "Comment on B2" : "Comment on selected words";
    if (csv) {
      (await screen.findByRole("gridcell", { name: "A1, Name" })).focus();
      await user.keyboard("{ArrowRight}{ArrowDown}");
    } else {
      await user.click(
        await screen.findByRole("button", { name: "Select words" }),
      );
      const words = screen.getByRole<HTMLTextAreaElement>("textbox", {
        name: `Words in ${filename}`,
      });
      words.setSelectionRange(0, 5);
      fireEvent.select(words);
    }
    await user.click(screen.getByRole("button", { name: label }));
    await user.type(
      screen.getByRole("textbox", { name: label }),
      "Please check",
    );
    await user.keyboard("{Enter}");
    expect(invoke).toHaveBeenCalledWith(
      "attachment_file_view",
      {
        workspace: "managed-workspace",
        id: file.id,
        drive: false,
        expectedLocator: file.locator,
      },
      undefined,
    );
    const quotes = quoteDraft("current-chat");
    expect(quotes).toEqual([
      expect.objectContaining({
        text: "Please check",
        selection: expect.objectContaining({
          source: {
            kind: "managed",
            workspace: "managed-workspace",
            id: file.id,
            name: filename,
            revision: file.locator,
          },
          location: csv
            ? { kind: "cells", sheet: "orders", range: "B2" }
            : { kind: "words", page: null, start: 0, end: 5 },
        }),
      }),
    ]);
    const client = createMockChatClient();
    await revalidateSelectionComments(client, "current-chat", quotes);
    preview.mockResolvedValue({
      ...facts,
      attachment: { ...file, locator: "checked/second" },
    });
    await expect(
      revalidateSelectionComments(client, "current-chat", quotes),
    ).rejects.toThrow("The original file changed or is unavailable");
    expect(quoteDraft("current-chat")).toBe(quotes);
  },
);
