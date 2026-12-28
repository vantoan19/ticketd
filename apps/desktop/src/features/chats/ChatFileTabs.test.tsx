// @vitest-environment jsdom
import { renderWithReads as render } from "@/test/render-with-reads";
import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { attachments, type HtmlPreviewSession } from "@/lib/api/attachments";
import { syncReview } from "@/lib/sync-review-api";
import { ChatFileTabs } from "./ChatFileTabs";
import { backKey } from "./sub-agent-words";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("the file tab bar appears around the conversation only while files are open", () => {
  const store = createOwnerTabsRegistry().forOwner({ kind: "chat", id: "c1" });
  render(
    <ChatFileTabs
      chatId="c1"
      conversation="Main Chat"
      store={store}
      onReturn={() => {}}
    >
      <p>Transcript</p>
    </ChatFileTabs>,
  );
  expect(screen.queryByRole("tablist")).toBeNull();
  act(() =>
    store.open({
      kind: "output",
      id: "tool1",
      title: "Build output",
      output: { command: "npm run build", text: "Build finished.", wrap: true },
    }),
  );
  expect(
    screen.getByRole("tab", { name: "Build output", selected: true }),
  ).toBeTruthy();
  expect(
    screen.getByRole("region", { name: "Output of npm run build" }).textContent,
  ).toContain("Build finished.");
  expect(screen.getByText("Transcript").closest("[inert]")).toBeTruthy();
  fireEvent.mouseDown(screen.getByRole("tab", { name: "Main Chat" }), {
    button: 0,
  });
  expect(screen.getByText("Transcript").closest("[inert]")).toBeNull();
  fireEvent.keyDown(screen.getByRole("tab", { name: "Build output" }), {
    key: "Delete",
  });
  expect(screen.queryByRole("tablist")).toBeNull();
  expect(screen.getByText("Transcript")).toBeTruthy();
});

test.each(["report.html", "bundle.zip"])(
  "%s uses the Workspace preview session and releases it when Escape returns to Chat",
  async (filename) => {
    const store = createOwnerTabsRegistry().forOwner({
      kind: "chat",
      id: "c1",
    });
    const file = {
      id: "attachment-1",
      display_name: filename,
      original_filename: filename,
      size_bytes: 200,
      kind: "local_snapshot" as const,
      locator: "attachment/bytes/report",
    };
    const session: HtmlPreviewSession = {
      origin: "http://127.0.0.1:43000",
      url: "http://127.0.0.1:43000/p/" + "a".repeat(64) + "/index.html",
      token: "a".repeat(64),
      nonce: "b".repeat(64),
      linkNonce: "c".repeat(64),
      pages: ["index.html"],
    };
    vi.spyOn(attachments, "workspaceId").mockResolvedValue("workspace");
    vi.spyOn(attachments, "resolve").mockResolvedValue(file);
    vi.spyOn(syncReview, "availability").mockResolvedValue([
      { id: file.id, state: "downloaded", progress: null },
    ]);
    vi.spyOn(attachments, "preview").mockResolvedValue({
      attachment: file,
      status: "available",
      media_type: null,
      message: null,
      can_open: true,
      usage: { total: 0, legacy_drafts_pending: false, entries: [] },
      ...(filename.endsWith(".zip")
        ? {
            html_bundle: { default_entry: "index.html", pages: ["index.html"] },
          }
        : { html: true }),
    });
    const open = vi
      .spyOn(attachments, "openHtmlPreview")
      .mockResolvedValue(session);
    const close = vi
      .spyOn(attachments, "closeHtmlPreview")
      .mockResolvedValue(undefined);
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    store.open({
      kind: "attachment",
      title: filename,
      target: { uri: "ticketd://attachment/workspace/attachment-1" },
    });
    render(
      <div onKeyDown={(event) => backKey(event, () => store.select(null))}>
        <ChatFileTabs
          chatId="c1"
          conversation="Main Chat"
          store={store}
          onReturn={() => {}}
        >
          <p>Transcript</p>
        </ChatFileTabs>
      </div>,
    );
    const frame = await screen.findByLabelText<HTMLIFrameElement>(
      `Report: ${filename}`,
    );
    expect(open).toHaveBeenCalledExactlyOnceWith("workspace", file.id);
    expect(frame.getAttribute("src")).toBe(session.url);
    expect(frame.getAttribute("srcdoc")).toBeNull();

    frame.focus();
    fireEvent(
      window,
      new MessageEvent("message", {
        origin: session.origin,
        source: frame.contentWindow,
        data: { type: "escape", nonce: session.nonce },
      }),
    );
    await waitFor(() =>
      expect(close).toHaveBeenCalledExactlyOnceWith(session.token),
    );
    expect(
      screen.getByRole("tab", { name: "Main Chat", selected: true }),
    ).toBeTruthy();
    expect(
      screen.getByRole("tab", { name: filename, selected: false }),
    ).toBeTruthy();
    expect(screen.queryByLabelText(`Report: ${filename}`)).toBeNull();
  },
);
