// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, it, vi } from "vitest";
import { useUndo } from "./use-undo";

afterEach(clearMocks);

it("stays where it is when a step can no longer be undone", async () => {
  mockIPC(() => {
    throw { code: "conflict", message: "The note changed" };
  });
  const done = vi.fn();
  const failed = vi.fn();
  const { result } = renderHook(() => useUndo("b1", done, failed));
  act(() =>
    result.current.did({ kind: "add", notes: [{ id: "n1", body: "a" }] }),
  );
  await act(() => result.current.undo());

  expect(failed).toHaveBeenCalled();
  // Told it failed: the page refreshes and goes nowhere.
  expect(done).toHaveBeenCalledWith(expect.anything(), "undo", false);
  // It no longer stands in front of the steps under it.
  expect(result.current.canUndo).toBe(false);
});

it("redoes the added notes that went when Undo is refused for others", async () => {
  const calls: unknown[] = [];
  mockIPC((_command, args) => {
    calls.push(args);
    if (JSON.stringify(args).includes("n2"))
      throw { code: "conflict", message: "The note changed" };
    return null;
  });
  const { result } = renderHook(() => useUndo("b1", vi.fn(), vi.fn()));
  const notes = [
    { id: "n1", body: "a" },
    { id: "n2", body: "b" },
  ];
  act(() => result.current.did({ kind: "add", notes }));
  await act(() => result.current.undo());
  expect(result.current.canUndo).toBe(false);
  expect(result.current.canRedo).toBe(true);

  calls.length = 0;
  await act(() => result.current.redo());
  expect(calls).toHaveLength(1);
  expect(JSON.stringify(calls)).toContain("n1");
  expect(result.current.canUndo).toBe(true);
});
