// @vitest-environment jsdom
import { cleanup, renderHook, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, it } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { useBoardChat } from "./use-board-chat";

afterEach(() => {
  cleanup();
  clearMocks();
});

it("starts a saved answer with a capital", async () => {
  const saved: string[] = [];
  mockIPC((command, args) => {
    if (command !== "add_note") return null;
    const { body } = (args as { note: { body: string } }).note;
    saved.push(body);
    return {
      id: "n1",
      board_id: "spring",
      body,
      x: 0,
      y: 0,
      width: 240,
      color: null,
      created_at: "",
    };
  });
  const stage = { current: document.createElement("div") };
  const hook = renderHook(() => useBoardChat("spring", "c1", stage), {
    wrapper: TestReads,
  });
  hook.result.current!.keep(" sample words ");
  await waitFor(() => expect(saved).toEqual(["Sample words"]));
});
