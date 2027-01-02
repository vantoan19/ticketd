// @vitest-environment jsdom
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import {
  anchorGroup,
  useTranscriptScroll,
} from "@/features/chats/use-transcript-scroll";

/** A ResizeObserver the test triggers, with what each one watches. */
const observers: { callback: ResizeObserverCallback; watched: Element[] }[] =
  [];
window.ResizeObserver = class {
  private entry: (typeof observers)[number];
  constructor(callback: ResizeObserverCallback) {
    this.entry = { callback, watched: [] };
    observers.push(this.entry);
  }
  observe(element: Element) {
    this.entry.watched.push(element);
  }
  unobserve() {}
  disconnect() {
    this.entry.watched = [];
  }
};
/** The browser reports a size change of `element`. */
const resized = (element: Element) =>
  act(() => {
    for (const { callback, watched } of observers)
      if (watched.includes(element))
        callback([], {} as unknown as ResizeObserver);
  });

afterEach(() => {
  cleanup();
  observers.length = 0;
});

let chatCount = 0;
function Reading({
  chatId,
  columnKey,
}: {
  chatId?: string;
  columnKey?: string;
}) {
  const [id] = useState(() => chatId ?? `c${++chatCount}`);
  const { root, content, following, onScroll, reading, follow } =
    useTranscriptScroll(id);
  return (
    <>
      <div ref={root} data-testid="box" onScroll={onScroll}>
        <div key={columnKey} ref={content}>
          <button
            data-anchor="step"
            type="button"
            onClick={(event) => reading.keep(event.currentTarget, "step-body")}
          >
            Expand Step
          </button>
          <div id="step-body" />
        </div>
      </div>
      <button
        type="button"
        onClick={() => {
          const match = root.current?.firstElementChild;
          if (match instanceof HTMLElement) reading.jump?.(match);
        }}
      >
        Jump to match
      </button>
      <p data-testid="state">{following ? "following" : "stopped"}</p>
      <div className="chat-jump">
        <button type="button" onClick={follow}>
          Jump to latest
        </button>
      </div>
    </>
  );
}

/**
 * Sizes the scroller as a browser would, which jsdom does not: the offset is
 * clamped to what can scroll.
 */
function size(box: HTMLElement, height: number, content: number) {
  let top = Math.max(0, Math.min(box.scrollTop, content - height));
  Object.defineProperties(box, {
    clientHeight: { configurable: true, value: height },
    scrollHeight: { configurable: true, value: content },
    scrollTop: {
      configurable: true,
      // A detached element reads 0, as WebKit and Chromium do.
      get: () => (box.isConnected ? top : 0),
      set: (value: number) => {
        top = Math.max(0, Math.min(value, content - height));
      },
    },
  });
}

function setup(chatId?: string) {
  const view = render(<Reading {...(chatId && { chatId })} />);
  const box = view.getByTestId("box");
  const column = box.firstElementChild!;
  const state = () => view.getByTestId("state").textContent;
  return { box, column, state, view };
}

/** The reader turns the wheel up, then the browser scrolls. */
function wheelUp(box: HTMLElement, to: number) {
  fireEvent.wheel(box, { deltaY: -(box.scrollTop - to) });
  box.scrollTop = to;
  fireEvent.scroll(box);
}

test.each([60, 270])(
  "opening with %ipx available pauses following and reveals only what is needed",
  (room) => {
    const { box, column, state, view } = setup();
    size(box, 400, 1000);
    resized(column);
    const trigger = view.getByRole("button", { name: "Expand Step" });
    const detail = document.getElementById("step-body")!;
    const rect = (top: number, height: number) =>
      ({ top, height, bottom: top + height }) as DOMRect;
    trigger.getBoundingClientRect = () => rect(980 - room - box.scrollTop, 20);
    detail.getBoundingClientRect = () => rect(1000 - room - box.scrollTop, 500);

    fireEvent.click(trigger);
    expect(state()).toBe("stopped");
    size(box, 400, 1500);
    resized(column);
    const readingOffset = room === 60 ? 780 : 600;
    expect(box.scrollTop).toBe(readingOffset);

    // Jump to latest can reduce the viewport in a separate browser layout.
    size(box, 360, 1500);
    resized(box);
    const afterJumpStrip = readingOffset + (room === 60 ? 40 : 10);
    expect(box.scrollTop).toBe(afterJumpStrip);

    size(box, 460, 1750);
    resized(box);
    expect(box.scrollTop).toBe(afterJumpStrip);
    expect(state()).toBe("stopped");
    fireEvent.click(view.getByRole("button", { name: "Jump to latest" }));
    expect(box.scrollTop).toBe(1290);
    expect(state()).toBe("following");
  },
);

test("keeps an opened Step at its reading position when earlier work settles", () => {
  const { box, column, view } = setup();
  size(box, 400, 1000);
  resized(column);
  let addedAbove = 0;
  const rect = (top: number, height: number) =>
    ({ top, height, bottom: top + height }) as DOMRect;
  const earlier = document.createElement("div");
  earlier.dataset.anchor = "earlier";
  earlier.getBoundingClientRect = () => rect(625 - box.scrollTop, 20);
  column.prepend(earlier);
  const trigger = view.getByRole("button", { name: "Expand Step" });
  trigger.getBoundingClientRect = () =>
    rect(700 + addedAbove - box.scrollTop, 20);
  const detail = document.getElementById("step-body")!;
  detail.getBoundingClientRect = () =>
    rect(720 + addedAbove - box.scrollTop, 260);

  fireEvent.click(trigger);
  size(box, 400, 1180);
  resized(column);
  const readingPosition = detail.getBoundingClientRect().top;
  expect(readingPosition).toBe(120);

  addedAbove = 36;
  size(box, 400, 1280);
  resized(column);
  expect(detail.getBoundingClientRect().top).toBe(readingPosition);

  // An intentional transcript scroll picks a new position.
  wheelUp(box, 570);
  addedAbove += 36;
  size(box, 400, 1320);
  resized(column);
  expect(box.scrollTop).toBe(570);
});

test("keeps the focused output anchored as its Step changes above it", async () => {
  const { box, column, view } = setup();
  size(box, 400, 1000);
  resized(column);
  let triggerTop = 700;
  let outputTop = 760;
  const rect = (top: number, height: number) =>
    ({ top, height, bottom: top + height }) as DOMRect;
  const trigger = view.getByRole("button", { name: "Expand Step" });
  trigger.getBoundingClientRect = () => rect(triggerTop - box.scrollTop, 20);
  const body = document.getElementById("step-body")!;
  body.getBoundingClientRect = () => rect(outputTop - box.scrollTop, 260);
  const output = document.createElement("div");
  output.tabIndex = 0;
  output.getBoundingClientRect = body.getBoundingClientRect;
  body.append(output);

  fireEvent.click(trigger);
  size(box, 400, 1180);
  resized(column);
  fireEvent.keyDown(trigger, { key: "Tab" });
  act(() => output.focus());
  // The browser scrolls after dispatching focusin and before the next frame.
  box.scrollTop += 40;
  fireEvent.scroll(box);
  await act(async () => {
    await new Promise<void>((resolve) =>
      requestAnimationFrame(() => resolve()),
    );
  });
  const readingPosition = output.getBoundingClientRect().top;
  expect(readingPosition).toBe(120);

  // The finished Step can have a shorter header than the running Step.
  outputTop -= 1;
  size(box, 400, 1200);
  resized(column);
  expect(output.getBoundingClientRect().top).toBe(readingPosition);
  expect(document.activeElement).toBe(output);

  // Both a finished Turn line and another Step can arrive above the output.
  triggerTop += 36;
  outputTop += 36;
  size(box, 400, 1300);
  resized(column);
  expect(output.getBoundingClientRect().top).toBe(readingPosition);
  outputTop += 28;
  size(box, 400, 1400);
  resized(column);
  expect(output.getBoundingClientRect().top).toBe(readingPosition);

  wheelUp(box, 580);
  outputTop += 36;
  size(box, 400, 1500);
  resized(column);
  expect(box.scrollTop).toBe(580);
});

test("keeps a focused result in view when the window shrinks", async () => {
  vi.stubGlobal("innerHeight", 800);
  const frame = () =>
    act(async () => {
      await new Promise<void>((resolve) =>
        requestAnimationFrame(() => resolve()),
      );
    });
  try {
    const user = userEvent.setup();
    const { box, column, view } = setup();
    size(box, 600, 1000);
    resized(column);
    const rect = (top: number, height: number) =>
      ({ top, height, bottom: top + height }) as DOMRect;
    let earlier = 0;
    const trigger = view.getByRole("button", { name: "Expand Step" });
    trigger.getBoundingClientRect = () =>
      rect(920 + earlier - box.scrollTop, 20);
    const body = document.getElementById("step-body")!;
    body.getBoundingClientRect = () => rect(940 + earlier - box.scrollTop, 100);
    const action = document.createElement("button");
    action.type = "button";
    action.textContent = "Copy SHA";
    action.getBoundingClientRect = () =>
      rect(1000 + earlier - box.scrollTop, 28);
    body.append(action);

    await user.tab();
    expect(document.activeElement).toBe(trigger);
    // A browser adjustment can occur before Enter, with its scroll event
    // delivered after the disclosure has opened.
    box.scrollTop = 360;
    await user.keyboard("{Enter}");
    fireEvent.scroll(box);
    size(box, 580, 1150);
    resized(box);
    await frame();
    await user.tab();
    await frame();
    expect(document.activeElement).toBe(action);
    expect(body.getBoundingClientRect().bottom).toBe(580);
    const beforeResize = box.scrollTop;

    vi.stubGlobal("innerHeight", 795);
    size(box, 575, 1150);
    fireEvent.resize(window);
    resized(box);
    expect(box.scrollTop).toBe(beforeResize);

    // A dock change by itself keeps the reading offset.
    size(box, 500, 1150);
    resized(box);
    expect(box.scrollTop).toBe(beforeResize);
    size(box, 575, 1150);
    resized(box);

    vi.stubGlobal("innerHeight", 600);
    size(box, 410, 1300);
    fireEvent.resize(window);
    resized(box);
    await frame();
    expect(document.activeElement).toBe(action);
    expect(action.getBoundingClientRect().bottom).toBeLessThanOrEqual(410);
    expect(body.getBoundingClientRect().bottom).toBe(410);

    // Subsequent Steps preserve the corrected reading offset.
    earlier = 36;
    size(box, 410, 1336);
    resized(column);
    expect(body.getBoundingClientRect().bottom).toBe(410);

    // An explicit wheel scroll releases the disclosure, even with focus held.
    wheelUp(box, 430);
    vi.stubGlobal("innerHeight", 580);
    size(box, 390, 1336);
    fireEvent.resize(window);
    resized(box);
    expect(document.activeElement).toBe(action);
    expect(box.scrollTop).toBe(430);
  } finally {
    vi.unstubAllGlobals();
  }
});

test("opening a short result reveals its body through every frame of the Jump strip", () => {
  const { box, column, view } = setup();
  size(box, 400, 1000);
  resized(column);
  const trigger = view.getByRole("button", { name: "Expand Step" });
  const detail = document.getElementById("step-body")!;
  const rect = (top: number, height: number) =>
    ({ top, height, bottom: top + height }) as DOMRect;
  trigger.getBoundingClientRect = () => rect(960 - box.scrollTop, 20);
  detail.getBoundingClientRect = () => rect(980 - box.scrollTop, 74);
  const strip = view.getByRole("button", {
    name: "Jump to latest",
  }).parentElement!;
  let moving = true;
  strip.getAnimations = () =>
    moving ? [{ playState: "running" } as Animation] : [];

  fireEvent.click(trigger);
  for (const height of [400, 379, 368, 360]) {
    moving = height !== 360;
    size(box, height, 1130);
    resized(box);
    expect(detail.getBoundingClientRect().bottom).toBe(height);
  }
});

test("a short disclosure remains fully visible after its layout settles", () => {
  vi.useFakeTimers();
  try {
    const { box, column, view } = setup();
    size(box, 400, 1000);
    resized(column);
    const trigger = view.getByRole("button", { name: "Expand Step" });
    const detail = document.getElementById("step-body")!;
    let shifted = 0;
    const rect = (top: number, height: number) =>
      ({ top, height, bottom: top + height }) as DOMRect;
    trigger.getBoundingClientRect = () =>
      rect(960 + shifted - box.scrollTop, 20);
    detail.getBoundingClientRect = () =>
      rect(980 + shifted - box.scrollTop, 74);

    fireEvent.click(trigger);
    size(box, 360, 1130);
    resized(box);
    expect(detail.getBoundingClientRect().bottom).toBe(360);

    // Responsive layout can move the detail after the first resize without
    // changing the scroller or column size a second time.
    shifted = 19;
    act(() => vi.advanceTimersToNextFrame());
    expect(detail.getBoundingClientRect().bottom).toBe(360);
  } finally {
    vi.useRealTimers();
  }
});

test.each([
  { height: 200, content: 100, expected: "following" },
  { height: 200, content: 1000, expected: "stopped" },
])(
  "jumping to a match leaves the transcript $expected",
  ({ height, content, expected }) => {
    const { box, column, state, view } = setup();
    size(box, height, content);
    resized(column);
    fireEvent.click(view.getByRole("button", { name: "Jump to match" }));
    expect(state()).toBe(expected);
  },
);

test("content that grows before the scroll event lands keeps following", () => {
  const { box, column, state } = setup();
  size(box, 200, 1000);
  resized(column);
  expect(box.scrollTop).toBe(800);
  // More arrives before the browser delivers the scroll from that pin: the
  // event sees the end 200px further on, yet nobody scrolled up.
  size(box, 200, 1200);
  fireEvent.scroll(box);
  expect(state()).toBe("following");
  resized(column);
  expect(box.scrollTop).toBe(1000);
});

test("scroll anchoring keeps watching when the picker replaces the column", () => {
  const { box, view } = setup();
  size(box, 200, 1000);
  resized(box.firstElementChild!);
  expect(box.scrollTop).toBe(800);

  view.rerender(<Reading columnKey="picker" />);
  size(box, 200, 1200);
  resized(box.firstElementChild!);
  expect(box.scrollTop).toBe(1000);
});

test("a growing dock that shrinks the scroller keeps the bottom in view", () => {
  const { box, column, state } = setup();
  size(box, 400, 1000);
  resized(column);
  expect(box.scrollTop).toBe(600);
  // The approval dock appears: the scroller loses 200px, the content is the same.
  size(box, 200, 1000);
  resized(box);
  expect(box.scrollTop).toBe(800);
  expect(state()).toBe("following");
});

test("scrolling up still stops following, and the bottom resumes it", () => {
  const { box, column, state } = setup();
  size(box, 200, 1000);
  resized(column);
  fireEvent.scroll(box);
  wheelUp(box, 500);
  expect(state()).toBe("stopped");
  // While stopped, growth leaves the reader where they are.
  size(box, 200, 1400);
  resized(column);
  expect(box.scrollTop).toBe(500);
  fireEvent.wheel(box, { deltaY: 700 });
  box.scrollTop = 1200;
  fireEvent.scroll(box);
  expect(state()).toBe("following");
  resized(column);
  expect(box.scrollTop).toBe(1200);
});

// LIVE-1: answering an approval removes its card; the scroller grows, the
// browser clamps the offset, and the next step lands before that clamp's scroll
// event. The smaller offset is not the reader leaving.
test("a dock that shrinks, then content that arrives, keeps following", () => {
  const { box, column, state } = setup();
  size(box, 200, 1000);
  resized(column);
  expect(box.scrollTop).toBe(800);
  size(box, 300, 1000);
  expect(box.scrollTop).toBe(700);
  size(box, 300, 1100);
  fireEvent.scroll(box);
  expect(state()).toBe("following");
  resized(box);
  resized(column);
  expect(box.scrollTop).toBe(800);
});

// LIVE-2: the turn folds (the content shrinks by its steps), the files and
// records rows arrive, then the clamp's scroll event: still following, so the
// end of the answer stays in view.
test("the fold shrinking the turn, then rows that arrive, keeps following", () => {
  const { box, column, state } = setup();
  size(box, 500, 4000);
  resized(column);
  expect(box.scrollTop).toBe(3500);
  size(box, 500, 1000);
  size(box, 500, 1100);
  fireEvent.scroll(box);
  expect(state()).toBe("following");
  resized(column);
  expect(box.scrollTop).toBe(600);
});

// MOTION-18: a small wheel up inside the bottom band is the reader leaving,
// and the next token does not snap them back.
test("the Jump strip closing at the end is not the reader scrolling up", () => {
  const { box, column, state } = setup();
  size(box, 200, 1000);
  resized(column);
  wheelUp(box, 500);
  expect(state()).toBe("stopped");
  // End: the keydown, then the browser scrolls to the end of the shorter scroller.
  fireEvent.keyDown(box, { key: "End" });
  box.scrollTop = 1000;
  fireEvent.scroll(box);
  expect(state()).toBe("following");
  // The strip closes under the reader, the scroller grows by 40px and the offset
  // clamps, an event that lands within the key's half second.
  size(box, 240, 1000);
  fireEvent.scroll(box);
  expect(box.scrollTop).toBe(760);
  expect(state()).toBe("following");
});

// A resize that moves nothing sends no scroll event, so the scroller's new
// height must count as seen: a later scroll up is the reader, not a clamp.
test("a taller scroller, then the reader scrolling up, stays stopped", () => {
  const { box, column, state } = setup();
  size(box, 200, 1000);
  resized(column);
  wheelUp(box, 757);
  expect(state()).toBe("stopped");
  // The Jump strip closes: 240px of scroller, the offset still fits and stays.
  size(box, 240, 1000);
  resized(box);
  expect(box.scrollTop).toBe(757);
  wheelUp(box, 755);
  expect(state()).toBe("stopped");
  // More content then arrives; the reader stays where they are.
  size(box, 240, 1100);
  resized(column);
  expect(box.scrollTop).toBe(755);
});

test("a small wheel up stops following", () => {
  const { box, column, state } = setup();
  size(box, 200, 1000);
  resized(column);
  fireEvent.scroll(box);
  wheelUp(box, 796);
  expect(state()).toBe("stopped");
  size(box, 200, 1040);
  resized(column);
  expect(box.scrollTop).toBe(796);
});

// MOTION-1: the position is kept while reading, not read from a detached
// scroller on the way out.
test("reopening a Chat restores where the reader left it", () => {
  const first = setup("kept");
  size(first.box, 200, 1000);
  resized(first.column);
  wheelUp(first.box, 400);
  first.view.unmount();
  // The new scroller is not sized yet when it opens: record what it is given.
  const given: number[] = [];
  const own = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTop");
  Object.defineProperty(HTMLDivElement.prototype, "scrollTop", {
    configurable: true,
    get: () => given.at(-1) ?? 0,
    set: (value: number) => given.push(value),
  });
  try {
    render(<Reading chatId="kept" />);
  } finally {
    delete (HTMLDivElement.prototype as { scrollTop?: number }).scrollTop;
    if (own) Object.defineProperty(Element.prototype, "scrollTop", own);
  }
  expect(given[0]).toBe(400);
});

test("reopening after a layout change keeps the same Step in view", () => {
  let rowTop = 520;
  const rect = (top: number, height: number) =>
    ({ top, bottom: top + height, height }) as DOMRect;
  const layout = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      if (this.dataset.testid === "box") return rect(0, 200);
      if (this.dataset.anchor === "step") {
        const scroll = this.closest<HTMLElement>('[data-testid="box"]')!;
        return rect(rowTop - scroll.scrollTop, 20);
      }
      return rect(0, 0);
    });
  try {
    const before = setup("reopened-step");
    size(before.box, 200, 1200);
    resized(before.column);
    wheelUp(before.box, 500);
    expect(
      before.view
        .getByRole("button", { name: "Expand Step" })
        .getBoundingClientRect().top,
    ).toBe(20);
    before.view.unmount();

    rowTop = 680;
    const after = setup("reopened-step");
    size(after.box, 200, 1350);
    resized(after.column);
    expect(
      after.view
        .getByRole("button", { name: "Expand Step" })
        .getBoundingClientRect().top,
    ).toBe(20);
    expect(after.state()).toBe("stopped");
  } finally {
    layout.mockRestore();
  }
});

test("reopening keeps the saved row through provisional layout and its scroll event", () => {
  const offsets = new WeakMap<Element, number>();
  let rowTop = 330;
  let provisionalTop: number | undefined;
  const rect = (top: number, height: number) =>
    new DOMRect(0, top, 600, height);
  const getTop = vi
    .spyOn(Element.prototype, "scrollTop", "get")
    .mockImplementation(function (this: Element) {
      return offsets.get(this) ?? 0;
    });
  const setTop = vi
    .spyOn(Element.prototype, "scrollTop", "set")
    .mockImplementation(function (this: Element, value: number) {
      offsets.set(this, Math.max(0, Math.min(value, 598)));
    });
  const clientHeight = vi
    .spyOn(Element.prototype, "clientHeight", "get")
    .mockReturnValue(306);
  const scrollHeight = vi
    .spyOn(Element.prototype, "scrollHeight", "get")
    .mockReturnValue(904);
  const layout = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      const box = this.closest<HTMLElement>('[data-testid="box"]');
      if (this === box) return rect(48, 306);
      if (this.dataset.anchor !== "step" || !box) return rect(0, 0);
      const top = provisionalTop ?? rowTop;
      provisionalTop = undefined;
      return rect(48 + top - box.scrollTop, 52);
    });
  const chatId = "reopening-provisional-layout";
  try {
    const initial = setup(chatId);
    wheelUp(initial.box, 318);
    initial.view.unmount();

    for (let index = 0; index < 3; index += 1) {
      // The opening layout can temporarily measure an extra wrapped line
      // above the saved row. The programmatic scroll event arrives first.
      provisionalTop = rowTop + 22;
      const reopened = setup(chatId);
      fireEvent.scroll(reopened.box);
      resized(reopened.column);
      const row = reopened.view.getByRole("button", { name: "Expand Step" });
      expect(reopened.box.scrollTop).toBe(318);
      expect(row.getBoundingClientRect().top).toBe(60);
      expect(reopened.state()).toBe("stopped");
      reopened.view.unmount();
    }

    // When the wrapping really changed, preserve the position in the row.
    rowTop += 22;
    const rewrapped = setup(chatId);
    fireEvent.scroll(rewrapped.box);
    resized(rewrapped.column);
    expect(rewrapped.box.scrollTop).toBe(340);
    expect(
      rewrapped.view
        .getByRole("button", { name: "Expand Step" })
        .getBoundingClientRect().top,
    ).toBe(60);
  } finally {
    layout.mockRestore();
    scrollHeight.mockRestore();
    clientHeight.mockRestore();
    setTop.mockRestore();
    getTop.mockRestore();
  }
});

function Folding({ folded }: { folded: boolean }) {
  const { root, content, onScroll } = useTranscriptScroll("folding");
  return (
    <div ref={root} data-testid="box" onScroll={onScroll}>
      <div ref={content}>
        <div data-anchor="">
          {!folded && <div data-anchor="" data-testid="steps" />}
          {!folded && <div data-anchor="answer" data-testid="answer" />}
        </div>
        {folded && <div data-anchor="answer" data-testid="answer" />}
      </div>
    </div>
  );
}

// LIVE-2, read from further up: the fold remounts the answer outside the
// turn's rows. The answer the reader is in stays where it was on screen.
test("a reader in the answer keeps their place when the turn folds", () => {
  let answerTop = 300;
  const rect = (top: number, height: number) =>
    ({ top, bottom: top + height }) as DOMRect;
  const own = Element.prototype.getBoundingClientRect;
  const view = render(<Folding folded={false} />);
  const box = view.getByTestId("box");
  Element.prototype.getBoundingClientRect = function (this: HTMLElement) {
    if (this === box) return rect(0, 200);
    if (this.dataset.testid === "steps") return rect(-box.scrollTop, 300);
    if (this.dataset.testid === "answer")
      return rect(answerTop - box.scrollTop, 900);
    return rect(-box.scrollTop, 1200);
  };
  try {
    size(box, 200, 1200);
    resized(box.firstElementChild!);
    wheelUp(box, 500);
    // The steps above the answer fold away: the answer moves up 250px.
    view.rerender(<Folding folded />);
    answerTop = 50;
    size(box, 200, 950);
    resized(box.firstElementChild!);
    expect(box.scrollTop).toBe(250);
  } finally {
    Element.prototype.getBoundingClientRect = own;
  }
});

function Paging({ earlier, group }: { earlier: boolean; group: boolean }) {
  const { root, content, onScroll } = useTranscriptScroll(`paging:${group}`, {
    historyStart: earlier ? 1 : 201,
  });
  return (
    <div ref={root} data-testid="box" onScroll={onScroll}>
      <div ref={content}>
        {earlier && <div data-anchor="earlier" data-testid="earlier" />}
        <div
          key={String(earlier)}
          {...(group
            ? anchorGroup(
                "work",
                earlier ? ["first", "reply", "last"] : ["reply"],
              )
            : { "data-anchor": "reply" })}
          data-testid="reply"
        />
      </div>
    </div>
  );
}

test.each([false, true])(
  "a prepended page restores a rebuilt reading anchor before resize is delivered (group: %s)",
  (group) => {
    let replyTop = 16;
    const rect = (top: number, height: number) =>
      ({ top, bottom: top + height }) as DOMRect;
    const own = Element.prototype.getBoundingClientRect;
    const view = render(<Paging earlier={false} group={group} />);
    const box = view.getByTestId("box");
    Element.prototype.getBoundingClientRect = function (this: HTMLElement) {
      if (this === box) return rect(0, 200);
      if (this.dataset.testid === "reply")
        return rect(replyTop - box.scrollTop, 500);
      return rect(16 - box.scrollTop, replyTop - 16);
    };
    try {
      size(box, 200, 1000);
      resized(box.firstElementChild!);
      wheelUp(box, 165);

      replyTop += 3500;
      size(box, 200, 4500);
      view.rerender(<Paging earlier group={group} />);
      expect(box.scrollTop).toBe(3665);

      resized(box.firstElementChild!);
      expect(box.scrollTop).toBe(3665);
    } finally {
      Element.prototype.getBoundingClientRect = own;
    }
  },
);

test("history keeps its reading anchor while the rebuilt turn has no scroll range", () => {
  const rect = (top: number, height: number) =>
    new DOMRect(0, top, 600, height);
  const view = render(<Paging earlier={false} group />);
  const box = view.getByTestId("box");
  const column = box.firstElementChild!;
  let replyTop = 16;
  const own = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function (this: HTMLElement) {
    if (this === box) return rect(0, 200);
    if (this.dataset.testid === "reply")
      return rect(replyTop - box.scrollTop, 500);
    return rect(16 - box.scrollTop, replyTop - 16);
  };
  try {
    size(box, 200, 1000);
    resized(column);
    wheelUp(box, 165);

    // WebKit lays out the rebuilt anchor before it accounts for the turn's
    // height in the scroller. Its clamp event must leave the anchor intact.
    replyTop += 3500;
    size(box, 200, 200);
    view.rerender(<Paging earlier group />);
    fireEvent.scroll(box);
    size(box, 200, 4500);
    resized(column);

    expect(box.scrollTop).toBe(3665);
  } finally {
    Element.prototype.getBoundingClientRect = own;
  }
});

test("every row reads one reading position for good, so a change to the Chat redraws only its own rows", () => {
  const given = new Set<unknown>();
  function Rows({ step }: { step: number }) {
    given.add(useTranscriptScroll("steady").reading);
    return <p>{step}</p>;
  }
  const { rerender } = render(<Rows step={1} />);
  rerender(<Rows step={2} />);
  expect(given.size).toBe(1);
});
