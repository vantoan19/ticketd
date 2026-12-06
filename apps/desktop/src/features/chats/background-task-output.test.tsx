// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { KEPT_CHARS, useTaskOutput } from "./background-task-output";
import type {
  BackgroundTask,
  BackgroundTaskOutput,
  ChatClient,
} from "./client";

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const read = (over: Partial<BackgroundTaskOutput>): BackgroundTaskOutput => ({
  text: "",
  offset: 0,
  next_offset: 0,
  size: 0,
  truncated: false,
  complete: false,
  ...over,
});

test("when the log's source changes from stored text to the file, it is read again from the start", async () => {
  const offsets: (number | undefined)[] = [];
  const replies = [
    read({ text: "live\n", offset: 0, next_offset: 9000, size: 9000 }),
    read({
      text: "file tail\n",
      offset: 100,
      next_offset: 9000,
      size: 9000,
      complete: true,
    }),
  ];
  const client = {
    backgroundTaskOutput: (_c: string, _t: string, offset?: number) => {
      offsets.push(offset);
      return Promise.resolve(replies.shift()!);
    },
  } as unknown as ChatClient;
  let props: { running: boolean; source: BackgroundTask["output_source"] } = {
    running: true,
    source: "rpc",
  };
  const { result, rerender } = renderHook(
    (p: typeof props) => useTaskOutput(client, "c", "t", p.running, p.source),
    { initialProps: props },
  );
  await act(async () => {});
  expect(result.current.log.text).toBe("live\n");
  props = { running: false, source: "file" };
  rerender(props);
  await act(async () => {});
  expect(offsets).toEqual([undefined, undefined]);
  expect(result.current.log.text).toBe("file tail\n");
});

test("a long log keeps only its end in memory and goes on from the backend's offset", async () => {
  const offsets: (number | undefined)[] = [];
  const chunk = "x".repeat(KEPT_CHARS - 10);
  const replies = [
    read({ text: chunk, offset: 0, next_offset: chunk.length }),
    read({
      text: "tail-of-log\n",
      offset: chunk.length,
      next_offset: chunk.length + 12,
    }),
  ];
  const client = {
    backgroundTaskOutput: (_c: string, _t: string, offset?: number) => {
      offsets.push(offset);
      return Promise.resolve(replies.shift()!);
    },
  } as unknown as ChatClient;
  const { result } = renderHook(() =>
    useTaskOutput(client, "c", "t", true, "rpc"),
  );
  await act(async () => {});
  expect(result.current.log.truncated).toBe(false);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1000);
  });
  expect(offsets).toEqual([undefined, chunk.length]);
  expect(result.current.log.text).toHaveLength(KEPT_CHARS);
  expect(result.current.log.text.endsWith("tail-of-log\n")).toBe(true);
  expect(result.current.log.truncated).toBe(true);
});

test("a log tab out of sight does not read, and reads from its cursor when shown", async () => {
  const offsets: (number | undefined)[] = [];
  const client = {
    backgroundTaskOutput: (_c: string, _t: string, offset?: number) => {
      offsets.push(offset);
      return Promise.resolve(
        read({
          text: "a\n",
          offset: offset ?? 0,
          next_offset: (offset ?? 0) + 2,
        }),
      );
    },
  } as unknown as ChatClient;
  const { rerender } = renderHook(
    (p: { enabled: boolean }) =>
      useTaskOutput(client, "c", "t", true, "rpc", p.enabled),
    { initialProps: { enabled: false } },
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(5000);
  });
  expect(offsets).toEqual([]);
  rerender({ enabled: true });
  await act(async () => {});
  expect(offsets).toEqual([undefined]);
  rerender({ enabled: false });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(5000);
  });
  expect(offsets).toEqual([undefined]);
  rerender({ enabled: true });
  await act(async () => {});
  expect(offsets).toEqual([undefined, 2]);
});
