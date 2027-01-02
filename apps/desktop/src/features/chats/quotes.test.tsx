// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { webcrypto } from "node:crypto";
import { afterEach, expect, test, vi } from "vitest";
import { readWorkspaceId } from "@/lib/api/workspace-id";
import {
  revalidateLineComments,
  type CommentLocation,
} from "./comment-anchors";
import { ChatError } from "./client";
import { createMockChatClient } from "./mock-client";
import { pictureDigest } from "./picture-comment-anchors";
import { prepareCommentSend } from "./prepare-comment-send";
import {
  clearQuoteDrafts,
  clearQuotes,
  quotedMessage,
  useQuotes,
} from "./quotes";

vi.mock("@/lib/api/workspace-id", () => ({
  readWorkspaceId: vi.fn(),
}));

afterEach(() => {
  cleanup();
  clearQuoteDrafts();
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

test("picture drafts recover words and numbered marks, and only Send accepts a fresh picture", async () => {
  vi.stubGlobal("crypto", webcrypto);
  vi.mocked(readWorkspaceId).mockResolvedValue("art-workspace");
  const original = "data:image/png;base64,AQID";
  const digest = await pictureDigest(original);
  const client = createMockChatClient();
  vi.spyOn(client, "validateLineComments").mockResolvedValue("reviewer");
  const read = vi.spyOn(client, "readLocalImage").mockResolvedValue(original);
  const path = "pictures/layout.png";
  const open = async () => {
    const view = renderHook(() => useQuotes("chat-1", true));
    await act(async () => {});
    return view;
  };
  const draft = await open();
  act(() => {
    for (const [x, words] of [
      [2000, "Keep this gap."],
      [7000, "Move the total."],
    ] as const)
      draft.result.current.addPictureComment(
        {
          source: { kind: "local", path },
          title: "Layout",
          digest,
          recipient: "reviewer",
          region: {
            kind: "image_region",
            x,
            y: 4000,
            width: 1000,
            height: 500,
          },
        },
        words,
      );
  });
  expect(localStorage.getItem(localStorage.key(0)!)).not.toContain(
    "data:image",
  );
  expect(read).not.toHaveBeenCalled();
  cleanup();
  clearQuoteDrafts();

  const restored = await open();
  const quotes = restored.result.current.quotes;
  expect(
    quotes.map((quote) => [
      quote.picture?.number,
      quote.picture?.region.x,
      quote.text,
    ]),
  ).toEqual([
    [1, 2000, "Keep this gap."],
    [2, 7000, "Move the total."],
  ]);
  await expect(
    prepareCommentSend(client, "chat-1", quotes, "queue", "reviewer"),
  ).rejects.toThrow(/Send the draft/);
  expect(read).not.toHaveBeenCalled();
  read.mockResolvedValueOnce("data:image/png;base64,BAUG");
  await expect(
    prepareCommentSend(client, "chat-1", quotes, "send", "reviewer"),
  ).rejects.toThrow(/Replace or remove/);
  expect(restored.result.current.quotes).toBe(quotes);

  vi.stubGlobal(
    "Image",
    class {
      naturalWidth = 1000;
      naturalHeight = 500;
      decode = async () => {};
    },
  );
  const drawing = {
    drawImage: vi.fn(),
    strokeRect: vi.fn(),
    fillRect: vi.fn(),
    fillText: vi.fn(),
    measureText: () => ({ width: 10 }),
  };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(
    drawing as unknown as CanvasRenderingContext2D,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(
    "data:image/png;base64,CAkL",
  );
  const outgoing = await prepareCommentSend(
    client,
    "chat-1",
    quotes,
    "send",
    "reviewer",
  );
  expect(outgoing.attachments).toEqual([
    { name: "Picture comment 1.png", dataUrl: "data:image/png;base64,CAkL" },
    { name: "Picture comment 2.png", dataUrl: "data:image/png;base64,CAkL" },
  ]);
  expect(drawing.drawImage).toHaveBeenNthCalledWith(
    1,
    expect.anything(),
    120,
    160,
    260,
    105,
    0,
    0,
    260,
    105,
  );
  expect(drawing.fillText.mock.calls.map(([label]) => label)).toEqual([
    "1",
    "2",
  ]);
  expect(quotedMessage(quotes, "")).toContain(
    "> Attached: Picture comment 2.png\n>\n> Comment:\n> Move the total.",
  );
  act(() => restored.result.current.removePicture(quotes[0]!.id));
  expect(restored.result.current.quotes[0]).toMatchObject({
    text: "Keep this gap.",
    pictureRemoved: 1,
  });
});

test("line comments reopen only in their own Workspace and Chat and clear after submission", async () => {
  const location: CommentLocation = {
    source: { kind: "file", path: "src/main.ts" },
    path: "src/main.ts",
    revision: "observed version",
    line: 10,
    side: "new",
  };
  const open = async (workspace: string, chat: string) => {
    vi.mocked(readWorkspaceId).mockResolvedValue(workspace);
    const view = renderHook(() => useQuotes(chat, true));
    await act(async () => {});
    return view;
  };
  const restart = () => {
    cleanup();
    clearQuoteDrafts();
  };
  const original = await open("first", "chat-1");
  act(() => {
    original.result.current.addComment(
      location,
      "reviewer",
      "  render();",
      "Handle failure.",
    );
    original.result.current.addComment(
      { ...location, line: 11 },
      "reviewer",
      "  report();",
      "Explain it.",
    );
  });
  act(() => {
    const [first, second] = original.result.current.quotes;
    original.result.current.editComment(first!.id, "Report a failure.");
    original.result.current.remove(second!.id);
  });
  restart();
  const otherWorkspace = await open("second", "chat-1");
  expect(otherWorkspace.result.current.quotes).toEqual([]);
  restart();
  const otherChat = await open("first", "chat-2");
  expect(otherChat.result.current.quotes).toEqual([]);
  restart();
  const restored = await open("first", "chat-1");
  expect(quotedMessage(restored.result.current.quotes, "")).toBe(
    "> From src/main.ts:10:\n> Line text:   render();\n>\n> Comment:\n> Report a failure.",
  );
  const quotes = restored.result.current.quotes;
  const previewLocalFile = vi.fn();
  const validateLineComments = vi.fn().mockResolvedValue("reviewer");
  const client = {
    ...createMockChatClient(),
    previewLocalFile,
    validateLineComments,
  };
  await expect(
    revalidateLineComments(client, "chat-1", quotes, "reviewer"),
  ).resolves.toBe("reviewer");
  expect(validateLineComments).toHaveBeenCalledExactlyOnceWith(
    "chat-1",
    [quotes[0]?.code],
    "reviewer",
  );
  expect(previewLocalFile).not.toHaveBeenCalled();
  validateLineComments.mockRejectedValue(
    new ChatError("failed", "The source is no longer available."),
  );
  await expect(
    revalidateLineComments(client, "chat-1", quotes, "reviewer"),
  ).rejects.toThrow(/no longer available/);
  expect(restored.result.current.quotes).toBe(quotes);
  expect(localStorage.getItem(localStorage.key(0)!)).not.toContain(
    "unselected line",
  );
  act(() => clearQuotes("chat-1", restored.result.current.quotes));
  restart();
  const submitted = await open("first", "chat-1");
  await waitFor(() => expect(submitted.result.current.quotes).toEqual([]));
});
