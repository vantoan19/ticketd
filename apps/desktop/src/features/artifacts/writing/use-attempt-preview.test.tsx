// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { useAttemptPreview } from "./use-attempt-preview";

afterEach(() => {
  cleanup();
  clearMocks();
});

const session = (digit: string) => {
  const token = digit.repeat(64);
  const origin = `http://127.0.0.1:500${digit}`;
  return {
    url: `${origin}/p/${token}/bag.html`,
    origin,
    token,
    nonce: token,
    linkNonce: token,
    pages: ["bag.html"],
  };
};

test("a screen that arrives waits for a preview that holds it", async () => {
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  let opened = 0;
  mockIPC(async (command) => {
    if (command !== "open_artifact_attempt_preview") return null;
    opened += 1;
    if (opened === 1) return session("1");
    await held;
    return session("2");
  });
  const bag = new Map([["bag", "one"]]);
  const both = new Map([...bag, ["payment", "two"]] as [string, string][]);
  const { result, rerender } = renderHook(
    ({ screens }) => useAttemptPreview("attempt", screens),
    { initialProps: { screens: bag } },
  );
  await waitFor(() =>
    expect(result.current.session?.token).toBe(session("1").token),
  );

  rerender({ screens: both });
  await waitFor(() => expect(opened).toBe(2));
  expect(result.current.session?.token).toBe(session("1").token);
  expect(result.current.screens.has("payment")).toBe(false);

  await act(async () => {
    release();
    await held;
  });
  await waitFor(() =>
    expect(result.current.session?.token).toBe(session("2").token),
  );
  expect(result.current.screens.has("payment")).toBe(true);
});

test("reopens an ended attempt preview even when the delivered files are unchanged", async () => {
  let opened = 0;
  mockIPC((command) => {
    if (command === "open_artifact_attempt_preview")
      return session(String(++opened));
    if (command === "renew_html_preview") return false;
    return null;
  });
  vi.useFakeTimers();
  try {
    const { result } = renderHook(() =>
      useAttemptPreview("attempt", new Map([["bag", "one"]])),
    );
    await act(async () => {});
    expect(result.current.session?.token).toBe(session("1").token);
    const previous = result.current.keyOf("bag");

    await act(() => vi.advanceTimersByTimeAsync(5 * 60_000));

    expect(result.current.session?.token).toBe(session("2").token);
    expect(result.current.keyOf("bag")).not.toBe(previous);
  } finally {
    vi.useRealTimers();
  }
});
