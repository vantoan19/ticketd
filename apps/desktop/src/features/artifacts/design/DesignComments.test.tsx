// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import {
  PreviewDiscussionContext,
  type PlaceMarks,
} from "../preview-discussion";
import { TestReads } from "@/lib/workspace-reads/testing";
import { DesignViewer } from "./DesignViewer";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

// Frames are drawn only where the canvas has a size.
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get: () => 1000,
  });
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    get: () => 800,
  });
});

afterEach(() => {
  cleanup();
  clearMocks();
});

const secret = "a".repeat(64);
const origin = "http://127.0.0.1:4000";
const session = {
  url: `${origin}/p/${secret}/index.html`,
  origin,
  token: secret,
  nonce: secret,
  linkNonce: secret,
  pages: ["index.html"],
};
const design = {
  screens: [
    {
      id: "payment",
      title: "Payment",
      width: 340,
      height: 648,
      destination: { file: "index.html", query: "", hash: "payment" },
    },
  ],
  states: [],
  flows: [{ id: "checkout", title: "Checkout", steps: ["payment"] }],
};
const pay = {
  selector: "#app > button:nth-of-type(1)",
  words: "Pay $54.00",
  control: true,
  x: 20,
  y: 560,
  width: 300,
  height: 48,
};

function marks(patch: Partial<PlaceMarks> = {}): PlaceMarks {
  return {
    pins: [],
    open: vi.fn<PlaceMarks["open"]>(),
    pick: vi.fn<PlaceMarks["pick"]>(),
    relocating: false,
    cancel: vi.fn<PlaceMarks["cancel"]>(),
    ...patch,
  };
}

function open(given: PlaceMarks) {
  mockIPC((command) =>
    command === "artifact_design"
      ? { status: "ready", design }
      : command === "open_artifact_preview"
        ? session
        : null,
  );
  const onFacts = vi.fn();
  render(
    <TestReads>
      <PreviewDiscussionContext.Provider value={{ onFacts, marks: given }}>
        <DesignViewer artifactId="a" versionId="v" member="index.html" />
      </PreviewDiscussionContext.Provider>
    </TestReads>,
  );
}

/** Stands for the page's bridge: answers the request for its elements. */
async function answer() {
  const frame = await waitFor(() => {
    const found = document.querySelector("iframe");
    expect(found).not.toBeNull();
    return found!;
  });
  const post = vi.spyOn(frame.contentWindow!, "postMessage");
  const surface = await screen.findByRole("application", {
    name: /^Comment on Payment/,
  });
  fireEvent.focus(surface);
  const sent = post.mock.calls.at(-1)![0] as { requestId: number };
  act(() => {
    window.dispatchEvent(
      new MessageEvent("message", {
        source: frame.contentWindow,
        origin,
        data: {
          type: "elements",
          nonce: secret,
          requestId: sent.requestId,
          items: [pay],
        },
      }),
    );
  });
  return { surface, post };
}

/** Comment mode, from the screen's own menu. */
async function comment() {
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "More for Payment" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Comment" }));
}

describe("comments on a Design", () => {
  it("pins Pay without pressing it, and asks the page only what stands there", async () => {
    const given = marks();
    open(given);
    await comment();
    const { surface, post } = await answer();

    fireEvent.keyDown(surface, { key: "ArrowDown" });
    fireEvent.keyDown(surface, { key: "Enter" });

    expect(given.pick).toHaveBeenCalledWith(
      expect.objectContaining({
        kind: "design",
        screen: "payment",
        flow: "checkout",
        step: 1,
        selector: pay.selector,
        words: "Pay $54.00",
      }),
    );
    // Nothing moved, submitted or played: the page was only asked for its elements.
    expect(
      post.mock.calls.map(([message]) => (message as { type: string }).type),
    ).toEqual(["elements-request"]);
    expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
  });

  it("leaves comment mode with Escape", async () => {
    open(marks());
    await comment();
    fireEvent.keyDown(
      await screen.findByRole("application", { name: /^Comment on/ }),
      { key: "Escape" },
    );
    expect(
      screen.queryByRole("application", { name: /^Comment on/ }),
    ).toBeNull();
  });

  it("names each pin for a screen reader and marks its screen", async () => {
    const given = marks({
      pins: [
        {
          id: "d1",
          number: 1,
          count: 2,
          current: false,
          locator: {
            kind: "design",
            screen: "payment",
            state: null,
            flow: null,
            step: null,
            title: "Payment",
            selector: pay.selector,
            words: pay.words,
            control: true,
            x: 8000,
            y: 9200,
            width: 0,
            height: 0,
          },
        },
      ],
    });
    open(given);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Comment 1 on Pay $54.00, 2 open",
      }),
    );
    expect(given.open).toHaveBeenCalledWith("d1");
    screen.getByLabelText("2 open comments");
  });
});
