// @vitest-environment jsdom
import { act, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { read } from "./catalog";
import { showAnswersByFrame } from "./engine";
import { fakeChangeSignal } from "./fake-signal";
import { keepUnchanged } from "./index";
import { deferred, wrap } from "./test-support";
import { useRead } from "./use-read";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("shows every answer of one frame in one draw, and at once when no frame will come", async () => {
  const frames: FrameRequestCallback[] = [];
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) =>
    frames.push(callback),
  );
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(false);
  const stop = showAnswersByFrame();
  try {
    const answers = {
      first: deferred<string>(),
      second: deferred<string>(),
      third: deferred<string>(),
      fourth: deferred<string>(),
    };
    const word = read({
      key: "word",
      call: (id: keyof typeof answers) => answers[id].promise,
      failure: "load the word",
    });
    let draws = 0;
    function Page() {
      draws += 1;
      const first = useRead(word, "first").value;
      const second = useRead(word, "second").value;
      const third = useRead(word, "third").value;
      const fourth = useRead(word, "fourth").value;
      return <output>{[first, second, third, fourth].join(" ")}</output>;
    }
    render(<Page />, { wrapper: wrap() });
    const shown = () => screen.getByRole("status").textContent.trim();
    await act(async () => frames.splice(0).forEach((frame) => frame(0)));

    draws = 0;
    await act(async () => {
      answers.first.resolve("one");
      await answers.first.promise;
      answers.second.resolve("two");
    });
    expect(shown()).toBe("");
    await act(async () => frames.splice(0).forEach((frame) => frame(0)));
    expect(shown()).toBe("one two");
    expect(draws).toBe(1);

    // Minimized before the frame that would have shown it.
    await act(async () => answers.third.resolve("three"));
    hidden.mockReturnValue(true);
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    expect(shown()).toBe("one two three");
    await act(async () => answers.fourth.resolve("four"));
    expect(shown()).toBe("one two three four");
  } finally {
    stop();
  }
});

it("keeps previous object references for equal answers and updates when data changes", async () => {
  const signal = fakeChangeSignal();
  let nextPayload = {
    count: 2,
    items: [
      { id: "a", label: "First" },
      { id: "b", label: "Second" },
    ],
  };
  const call = vi.fn(async () => ({
    count: nextPayload.count,
    items: nextPayload.items.map((item) => ({ ...item })),
  }));
  const summary = read({
    key: "equal-summary",
    call,
    failure: "load the summary",
  });

  const seen: (typeof nextPayload | undefined)[] = [];
  let draws = 0;
  function View() {
    draws += 1;
    const { value } = useRead(summary, null);
    seen.push(value);
    return (
      <output>{value ? `${value.count}:${value.items.length}` : ""}</output>
    );
  }

  render(<View />, { wrapper: wrap(signal) });
  await act(async () => {});
  const first = seen.at(-1);
  expect(first).toBeDefined();
  expect(call).toHaveBeenCalledTimes(1);

  // Structural equality helper keeps identical objects and nested parts.
  const copy = {
    count: 2,
    items: [
      { id: "a", label: "First" },
      { id: "b", label: "Second" },
    ],
  };
  expect(keepUnchanged(first, copy)).toBe(first);

  // An outside change returning an equal answer keeps the object reference and draws 0 times.
  draws = 0;
  await act(async () => signal.change());
  expect(call).toHaveBeenCalledTimes(2);
  expect(draws).toBe(0);
  expect(seen.at(-1)).toBe(first);

  // An outside change returning different data commits a new object immediately.
  nextPayload = {
    count: 3,
    items: [
      { id: "a", label: "First" },
      { id: "b", label: "Changed" },
    ],
  };
  await act(async () => signal.change());
  expect(call).toHaveBeenCalledTimes(3);
  expect(draws).toBe(1);
  const updated = seen.at(-1);
  expect(updated).not.toBe(first);
  expect(updated?.items[0]).toBe(first?.items[0]);
  expect(updated?.items[1]).not.toBe(first?.items[1]);
  expect(screen.getByRole("status").textContent).toBe("3:2");
});
