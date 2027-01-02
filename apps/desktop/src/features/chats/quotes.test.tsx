// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { readWorkspaceId } from "@/lib/api/workspace-id";
import {
  revalidateLineComments,
  type CommentLocation,
} from "./comment-anchors";
import { ChatError } from "./client";
import { createMockChatClient } from "./mock-client";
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
  const previewLocalFile = vi.fn().mockResolvedValue({
    kind: "text",
    revision: "observed version",
    text: "unselected line\r\n".repeat(9) + "  render();\r\n  report();",
  });
  const client = { ...createMockChatClient(), previewLocalFile };
  await expect(
    revalidateLineComments(client, "chat-1", quotes, "other"),
  ).rejects.toThrow(/different recipient/);
  expect(previewLocalFile).not.toHaveBeenCalled();
  await expect(
    revalidateLineComments(client, "chat-1", quotes, "reviewer"),
  ).resolves.toBe("reviewer");
  expect(previewLocalFile).toHaveBeenCalledExactlyOnceWith(
    "chat-1",
    "src/main.ts",
  );
  previewLocalFile.mockRejectedValue(new ChatError("gone", "Removed"));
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
