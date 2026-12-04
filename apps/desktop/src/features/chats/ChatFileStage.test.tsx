// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { attachments } from "@/lib/api/attachments";
import { ChatFileStage } from "./ChatFileStage";
import { ChatClientContext, type ChatClient } from "./client";
import { createMockChatClient } from "./mock-client";
import type { ChatFileTab } from "./chat-file-tabs";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function show(tab: ChatFileTab, overrides: Partial<ChatClient>) {
  render(
    <ChatClientContext value={{ ...createMockChatClient(), ...overrides }}>
      <ChatFileStage chatId="current-chat" tab={tab} />
    </ChatClientContext>,
  );
}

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
    { key: "1", kind: "sent", title: file.name, file },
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
    },
    { fileDiff, openFile },
  );
  expect(await screen.findByText("@@ -12,1 +12,1 @@")).toBeTruthy();
  expect(screen.getByText("+const updated = 2;")).toBeTruthy();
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
