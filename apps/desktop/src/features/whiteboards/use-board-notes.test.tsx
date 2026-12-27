// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { whiteboardApi, type Note } from "./api";
import { useBoardNotes } from "./use-board-notes";
import { useUndo } from "./use-undo";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const note: Note = {
  id: "n1",
  board_id: "spring",
  body: "Wrap the bowls",
  x: 84,
  y: 64,
  width: 240,
  color: null,
  tags: [],
  created_at: "2026-01-01T00:00:00Z",
};

it("takes back and redoes text, additions, moves, width and color", async () => {
  const change = vi.spyOn(whiteboardApi, "change").mockResolvedValue([]);
  const withdrawn = vi
    .spyOn(whiteboardApi, "setWithdrawn")
    .mockResolvedValue(undefined as never);
  vi.spyOn(whiteboardApi, "add").mockResolvedValue({ ...note, id: "n2" });
  const fail = vi.fn();
  // The read the hook gets never changes, so each step starts from `note`.
  const notes = [note];
  const wrote = async () => {};
  const { result } = renderHook(() => {
    const undo = useUndo("spring", () => {}, fail);
    return { undo, board: useBoardNotes({ notes, undo, wrote, fail }) };
  });
  const edits = [
    { body: "Wrap the cups" },
    { x: 116, y: 96 },
    { width: 320 },
    { color: "red" },
  ];
  for (const [index, patch] of edits.entries()) {
    act(() => void result.current.board.commit([{ id: "n1", ...patch }]));
    await waitFor(() => expect(change).toHaveBeenCalledTimes(index + 1));
  }
  await act(
    async () =>
      void (await result.current.board.add("spring", "Cups", {
        kind: "free",
        after: null,
        view_width: null,
      })),
  );

  change.mockClear();
  for (let step = 0; step < 5; step++)
    await act(() => result.current.undo.undo());
  expect(withdrawn.mock.calls).toEqual([["n2", true, expect.any(String)]]);
  expect(change.mock.calls.map(([changes]) => changes)).toEqual([
    [{ id: "n1", color: "" }],
    [{ id: "n1", width: 240 }],
    [{ id: "n1", x: 84, y: 64 }],
    [
      {
        id: "n1",
        body: "Wrap the bowls",
        was: "Wrap the cups",
        mark: { author: null, chat_id: null },
      },
    ],
  ]);
  expect(result.current.undo.canUndo).toBe(false);

  change.mockClear();
  for (let step = 0; step < 5; step++)
    await act(() => result.current.undo.redo());
  expect(change.mock.calls.map(([changes]) => changes)).toEqual(
    edits.map((patch) => [{ id: "n1", ...patch }]),
  );
  expect(withdrawn.mock.calls.at(-1)).toEqual(["n2", false, undefined]);
  expect(result.current.undo.canRedo).toBe(false);
  expect(fail).not.toHaveBeenCalled();
});

it.each([
  ["conflict", false],
  ["not_found", false],
  ["failed", true],
])("after a %s undo, keeps the step: %s", async (code, stays) => {
  const change = vi.spyOn(whiteboardApi, "change").mockResolvedValue([]);
  const { result } = renderHook(() =>
    useUndo(
      "spring",
      () => {},
      () => {},
    ),
  );
  const step = (x: number) => ({
    kind: "change" as const,
    before: [{ id: "n1", x }],
    after: [{ id: "n1", x: x + 8 }],
  });
  act(() => result.current.did(step(1)));
  act(() => result.current.did(step(2)));
  change.mockRejectedValueOnce({ code, message: "no" });
  await act(() => result.current.undo());
  await act(() => result.current.undo());
  // A step that can never apply leaves the way to the one under it.
  expect(change.mock.calls.map(([changes]) => changes[0]!.x)).toEqual(
    stays ? [2, 2] : [2, 1],
  );
});
