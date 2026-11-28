// @vitest-environment jsdom
import { renderHook } from "@testing-library/react";
import { expect, test } from "vitest";
import { useArrivals, useChunkStarts } from "@/features/chats/use-arrivals";

test("what a Chat opens with is history; what comes after is an arrival", () => {
  const { result, rerender } = renderHook(
    ({ keys, replaying }) => useArrivals("c1", keys, replaying),
    { initialProps: { keys: ["a", "b"], replaying: false } },
  );
  expect(result.current.fresh.size).toBe(0);
  rerender({ keys: ["a", "b", "c"], replaying: false });
  expect([...result.current.fresh]).toEqual(["c"]);
  // A key that was already known never becomes an arrival later.
  rerender({ keys: ["a", "b", "c"], replaying: false });
  expect([...result.current.fresh]).toEqual(["c"]);
});

test("replayed history never animates, and another Chat starts over", () => {
  const { result, rerender } = renderHook(
    ({ id, keys, replaying }) => useArrivals(id, keys, replaying),
    { initialProps: { id: "c1", keys: ["a"], replaying: true } },
  );
  rerender({ id: "c1", keys: ["a", "b", "c"], replaying: true });
  expect(result.current.fresh.size).toBe(0);
  rerender({ id: "c1", keys: ["a", "b", "c", "d"], replaying: false });
  expect([...result.current.fresh]).toEqual(["d"]);
  rerender({ id: "c2", keys: ["x", "y"], replaying: false });
  expect(result.current.fresh.size).toBe(0);
});

test("streamed text marks where each new chunk began, not the text it opened with", () => {
  const { result, rerender } = renderHook(
    ({ text, streaming }) => useChunkStarts(text, streaming),
    { initialProps: { text: "Hel", streaming: true } },
  );
  expect(result.current).toEqual([]);
  rerender({ text: "Hello wor", streaming: true });
  rerender({ text: "Hello world!", streaming: true });
  expect(result.current).toEqual([3, 9]);
  // The last words arrive with the end of the stream.
  rerender({ text: "Hello world! Bye", streaming: false });
  expect(result.current).toEqual([3, 9, 12]);
  // Text that is replaced, not extended, starts over.
  rerender({ text: "Another", streaming: false });
  expect(result.current).toEqual([]);
});

test("a complete reply that is not streaming has no chunks", () => {
  const { result, rerender } = renderHook(
    ({ text }) => useChunkStarts(text, false),
    { initialProps: { text: "Done." } },
  );
  rerender({ text: "Done. And more." });
  expect(result.current).toEqual([]);
});
