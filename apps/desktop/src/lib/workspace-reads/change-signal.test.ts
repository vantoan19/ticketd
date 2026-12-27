// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const token = vi.hoisted(() => vi.fn<() => Promise<number>>());
vi.mock("@/lib/api/changes", () => ({ changesClient: { token } }));

import { pollWorkspaceChanges, sampling } from "./change-signal";
import { deferred } from "./test-support";

describe("pollWorkspaceChanges", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    token.mockReset();
  });
  afterEach(() => vi.useRealTimers());

  it("reports only a token that moved, every two seconds, and stops with its last subscriber", async () => {
    token.mockResolvedValue(1);
    const signal = pollWorkspaceChanges();
    const onChange = vi.fn();
    const stop = signal.subscribe(onChange);
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(2000);
    expect(onChange).not.toHaveBeenCalled();

    token.mockResolvedValue(2);
    await vi.advanceTimersByTimeAsync(2000);
    expect(onChange).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(2000);
    expect(onChange).toHaveBeenCalledTimes(1);

    stop();
    const calls = token.mock.calls.length;
    await vi.advanceTimersByTimeAsync(6000);
    expect(token).toHaveBeenCalledTimes(calls);
  });

  it("counts a token read by catchUp as seen, so the next poll starts no second wave", async () => {
    token.mockResolvedValue(1);
    const signal = pollWorkspaceChanges();
    const onChange = vi.fn();
    signal.subscribe(onChange);
    await vi.advanceTimersByTimeAsync(0);

    token.mockResolvedValue(2);
    await signal.catchUp();
    await vi.advanceTimersByTimeAsync(2000);
    expect(onChange).not.toHaveBeenCalled();
  });

  it("ignores a poll answer that arrives after a newer catchUp", async () => {
    token.mockResolvedValue(1);
    const signal = pollWorkspaceChanges();
    const onChange = vi.fn();
    signal.subscribe(onChange);
    await vi.advanceTimersByTimeAsync(0);

    let late!: (value: number) => void;
    token.mockReturnValueOnce(new Promise<number>((ok) => (late = ok)));
    await vi.advanceTimersByTimeAsync(2000); // a poll is now waiting for its answer
    token.mockResolvedValue(2);
    await signal.catchUp();
    late(1); // the old answer, from before the write
    await vi.advanceTimersByTimeAsync(0);
    expect(onChange).not.toHaveBeenCalled();
  });

  it("holds startup reads until the baseline token arrives, with no change on quiet startup", async () => {
    const first = deferred<number>();
    token.mockReturnValueOnce(first.promise).mockResolvedValue(1);
    const signal = pollWorkspaceChanges();
    const onChange = vi.fn();
    signal.subscribe(onChange);

    let released = false;
    const wait = signal[sampling]?.wait();
    expect(wait).toBeDefined();
    void wait?.then(() => {
      released = true;
    });
    await vi.advanceTimersByTimeAsync(50);
    expect(released).toBe(false);

    first.resolve(1);
    await vi.advanceTimersByTimeAsync(0);
    expect(released).toBe(true);
    expect(signal[sampling]?.wait()).toBeUndefined();

    await vi.advanceTimersByTimeAsync(2000);
    expect(onChange).not.toHaveBeenCalled();
  });

  it("bounds a slow first check to 100ms and calls onReconcile when the delayed baseline arrives", async () => {
    const first = deferred<number>();
    token.mockReturnValueOnce(first.promise).mockResolvedValue(1);
    const signal = pollWorkspaceChanges();
    const events: string[] = [];
    const onChange = vi.fn(() => events.push("changed"));
    const onReconcile = vi.fn(() => events.push("reconcile"));
    signal.subscribe(onChange, undefined, onReconcile);

    let released = false;
    void signal[sampling]?.wait()?.then(() => {
      released = true;
    });
    await vi.advanceTimersByTimeAsync(99);
    expect(released).toBe(false);

    await vi.advanceTimersByTimeAsync(1);
    expect(released).toBe(true);

    first.resolve(1);
    await vi.advanceTimersByTimeAsync(0);
    expect(onReconcile).toHaveBeenCalledTimes(1);
    expect(onChange).not.toHaveBeenCalled();
    expect(events).toEqual(["reconcile"]);

    // Subsequent identical poll is quiet; a real move calls onChange.
    await vi.advanceTimersByTimeAsync(2000);
    expect(onChange).not.toHaveBeenCalled();
    token.mockResolvedValue(2);
    await vi.advanceTimersByTimeAsync(2000);
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(events).toEqual(["reconcile", "changed"]);
  });

  it("releases immediately when the first check fails and reconciles on the next success", async () => {
    token
      .mockRejectedValueOnce(new Error("busy"))
      .mockResolvedValueOnce(1)
      .mockResolvedValueOnce(1)
      .mockResolvedValueOnce(2);
    const signal = pollWorkspaceChanges();
    const events: string[] = [];
    const onChange = vi.fn(() => events.push("changed"));
    const onReconcile = vi.fn(() => events.push("reconcile"));
    signal.subscribe(onChange, undefined, onReconcile);

    let released = false;
    void signal[sampling]?.wait()?.then(() => {
      released = true;
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(released).toBe(true);
    expect(onChange).not.toHaveBeenCalled();
    expect(onReconcile).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(2000);
    expect(onReconcile).toHaveBeenCalledTimes(1);
    expect(onChange).not.toHaveBeenCalled();
    expect(events).toEqual(["reconcile"]);

    await vi.advanceTimersByTimeAsync(2000);
    expect(onReconcile).toHaveBeenCalledTimes(1);
    expect(onChange).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(2000);
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(events).toEqual(["reconcile", "changed"]);
  });

  it("drops stale baseline answers and rejections across unsubscribe and resubscribe", async () => {
    const firstMountPoll = deferred<number>();
    const secondMountPoll = deferred<number>();
    token
      .mockReturnValueOnce(firstMountPoll.promise)
      .mockReturnValueOnce(secondMountPoll.promise)
      .mockResolvedValue(5);

    const signal = pollWorkspaceChanges();
    const onChange = vi.fn();
    const stopFirst = signal.subscribe(onChange);
    let firstReleased = false;
    void signal[sampling]?.wait()?.then(() => {
      firstReleased = true;
    });
    stopFirst();
    await vi.advanceTimersByTimeAsync(0);
    expect(firstReleased).toBe(true);

    const stopSecond = signal.subscribe(onChange);
    let secondReleased = false;
    void signal[sampling]?.wait()?.then(() => {
      secondReleased = true;
    });

    // The first mount's late rejection must not bypass the second mount's baseline.
    firstMountPoll.reject(new Error("stale failure"));
    await vi.advanceTimersByTimeAsync(0);
    expect(secondReleased).toBe(false);

    secondMountPoll.resolve(5);
    await vi.advanceTimersByTimeAsync(0);
    expect(secondReleased).toBe(true);
    expect(onChange).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(2000);
    expect(onChange).not.toHaveBeenCalled();
    stopSecond();
  });
});
