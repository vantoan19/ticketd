// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useNoteLink } from "./use-note-link";

const openBoard = vi.fn();

beforeEach(() => {
  openBoard.mockClear();
  mockIPC((_, args) => {
    // "moved" now lies on another board; "gone" is in Trash.
    if ((args as { id: string }).id === "gone")
      return Promise.reject({ code: "not_found", message: "no note" });
    return {
      id: "moved",
      board_id: "autumn",
      body: "Gift box",
      x: 0,
      y: 0,
      width: 240,
      color: null,
      created_at: "",
    };
  });
});
afterEach(() => {
  cleanup();
  clearMocks();
});

/** Asked from beside `board`, or from another page. */
async function follow(note: string, board: string | null) {
  const hook = renderHook(() => useNoteLink(openBoard, board));
  act(() => hook.result.current.open({ note }));
  await waitFor(() => expect(hook.result.current.target).toBeDefined());
  return hook.result.current.target!;
}

it("goes to the board a note has moved to", async () => {
  const target = await follow("moved", "spring");
  expect(openBoard).toHaveBeenCalledWith("autumn");
  expect(target.error).toBeUndefined();
});

it("stays on the board on screen when the note is gone, and says so once", async () => {
  const target = await follow("gone", "spring");
  expect(openBoard).not.toHaveBeenCalled();
  expect(target.error).toBe(
    "Couldn’t open the note: it is in Trash or no longer exists.",
  );
});

it("opens the gallery from elsewhere when the note is gone", async () => {
  await follow("gone", null);
  expect(openBoard).toHaveBeenCalledWith(null);
});
