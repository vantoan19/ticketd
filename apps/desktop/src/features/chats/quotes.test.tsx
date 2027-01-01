// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { readWorkspaceId } from "@/lib/api/workspace-id";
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
      "src/main.ts:10",
      "  render();",
      "Handle failure.",
    );
    original.result.current.addComment(
      "src/main.ts:11",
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
  act(() => clearQuotes("chat-1", restored.result.current.quotes));
  restart();
  const submitted = await open("first", "chat-1");
  await waitFor(() => expect(submitted.result.current.quotes).toEqual([]));
});
