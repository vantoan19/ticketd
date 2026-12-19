// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatSentAttachments } from "./ChatTranscriptMedia";
import { ChatClientContext } from "./client";
import { createMockChatClient } from "./mock-client";

const { getDocument } = vi.hoisted(() => ({ getDocument: vi.fn() }));
vi.mock("pdfjs-dist/legacy/build/pdf.mjs", () => ({
  GlobalWorkerOptions: {},
  VerbosityLevel: { ERRORS: 0 },
  getDocument,
}));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test.each([1, 25, 100, 1000])(
  "a sent %i-page PDF loads only page one for its thumbnail",
  async (numPages) => {
    const getPage = vi.fn().mockResolvedValue({
      getViewport: ({ scale }: { scale: number }) => ({
        width: 612 * scale,
        height: 792 * scale,
      }),
      cleanup: vi.fn(),
      render: () => ({ promise: Promise.resolve() }),
    });
    getDocument.mockReturnValue({
      promise: Promise.resolve({ numPages, getPage }),
      destroy: vi.fn().mockResolvedValue(undefined),
    });
    const url = "data:image/png;base64,AAAA";
    vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(url);
    const client = createMockChatClient();
    const bytes = new Uint8Array([37, 80, 68, 70]);
    const read = vi
      .spyOn(client, "attachmentPreview")
      .mockResolvedValue({ kind: "pdf", bytes });

    render(
      <ChatClientContext value={client}>
        <ChatSentAttachments
          chatId="chat"
          files={[
            { id: "pdf", name: "report.pdf", media_type: "application/pdf" },
          ]}
          onOpen={() => {}}
        />
      </ChatClientContext>,
    );
    const card = screen.getByRole("button", { name: "report.pdf" });
    await waitFor(() => expect(card.querySelector("img")?.src).toBe(url));
    expect(read).toHaveBeenCalledExactlyOnceWith("chat", "pdf");
    expect(getPage).toHaveBeenCalledExactlyOnceWith(1);
  },
);
