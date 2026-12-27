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
