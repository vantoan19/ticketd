// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { DesignViewer } from "./DesignViewer";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const at_ = (hash: string) => ({ file: "index.html", query: "", hash });
const screenNamed = (title: string) => ({
  id: title,
  title,
  width: 340,
  height: 648,
  destination: at_(title),
});
/** A flow that shows the Bag twice. */
const design = {
  screens: ["Bag", "Payment", "Done", "Empty"].map(screenNamed),
  states: [],
  flows: [
    { id: "buy", title: "Buy a print", steps: ["Bag", "Payment", "Bag", "Done"] },
  ],
};
const secret = "a".repeat(64);
const session = {
  url: `http://127.0.0.1:4000/p/${secret}/index.html`,
  origin: "http://127.0.0.1:4000",
  token: secret,
  nonce: secret,
  linkNonce: secret,
  pages: ["index.html"],
};

/** A window of 1000 by 800 where every move is made at once. */
function room() {
  for (const side of ["clientWidth", "clientHeight"] as const)
    vi.spyOn(HTMLElement.prototype, side, "get").mockReturnValue(
      side === "clientWidth" ? 1000 : 800,
    );
  const media = window.matchMedia.bind(window);
  vi.spyOn(window, "matchMedia").mockImplementation((query) => ({
    ...media(query),
    matches: query.includes("reduced-motion"),
  }));
}

function backend(shown: unknown = design) {
  mockIPC((command) => {
    if (command === "artifact_design")
      return { status: "ready", design: shown };
    if (command === "open_artifact_preview") return session;
    if (command === "design_picture")
      return { status: "ready", url: "data:image/png;base64,AAAA" };
    return null;
  });
}

async function open(shown: unknown = design) {
  backend(shown);
  render(
    <TestReads>
      <DesignViewer artifactId="a" versionId="v" />
    </TestReads>,
  );
  await screen.findByRole("button", { name: "Empty" });
  await waitFor(() =>
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "Play" }).disabled,
    ).toBe(false),
  );
}

const click = (name: string) =>
  fireEvent.click(screen.getByRole("button", { name }));
/** What the bar at the bottom says: the screen and where it stands. */
const bar = () =>
  screen.getByRole("toolbar", { name: "Play" }).querySelector(".design-play-at")!
    .textContent;
const openScreens = () =>
  [...document.querySelectorAll("[data-screen][data-here]")].map((each) =>
    each.getAttribute("data-screen"),
  );

beforeEach(room);
afterEach(() => {
  cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

describe("Play", () => {
  it("walks a flow that shows a screen twice, goes back by those steps, and leaves you at the screen reached", async () => {
    await open();
    click("Play");
    expect(bar()).toBe("Bag1 of 4");
    click("Next screen");
    click("Next screen");
    expect(bar()).toBe("Bag3 of 4");
    click("Screen before");
    expect(bar()).toBe("Payment2 of 4");
    click("Next screen");
    click("Next screen");
    expect(bar()).toBe("Done4 of 4");
    click("Stop");
    expect(screen.queryByRole("toolbar", { name: "Play" })).toBeNull();
    expect(openScreens()).toEqual(["Done"]);
  });

  it("goes round, and takes the arrow keys and Escape", async () => {
    await open();
    click("Play");
    const stage = screen.getByRole("toolbar", { name: "Play" });
    fireEvent.keyDown(stage, { key: "ArrowLeft" });
    expect(bar()).toBe("Done4 of 4");
    fireEvent.keyDown(stage, { key: "ArrowRight" });
    expect(bar()).toBe("Bag1 of 4");
    fireEvent.keyDown(stage, { key: "ArrowRight" });
    fireEvent.keyDown(stage, { key: "Escape" });
    expect(openScreens()).toEqual(["Payment"]);
  });

  it("follows the screens in reading order without a flow", async () => {
    await open({ ...design, flows: [] });
    click("Play");
    expect(bar()).toBe("Bag1 of 4");
    click("Next screen");
    expect(bar()).toBe("Payment2 of 4");
  });

  it("offers the flows when there are several, and all screens", async () => {
    await open({
      ...design,
      flows: [
        ...design.flows,
        { id: "give", title: "Give a print", steps: ["Empty", "Done"] },
      ],
    });
    fireEvent.keyDown(screen.getByRole("button", { name: "Play" }), {
      key: "Enter",
    });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Give a print" }),
    );
    expect(bar()).toBe("Empty1 of 2");
    click("Stop");
    fireEvent.keyDown(screen.getByRole("button", { name: "Play" }), {
      key: "Enter",
    });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "All screens" }),
    );
    // From the screen reached, in reading order.
    expect(bar()).toMatch(/of 4$/);
  });
});

describe("arrows", () => {
  const drawn = () =>
    [...document.querySelectorAll("[data-arrow]")].map((each) =>
      each.getAttribute("data-arrow"),
    );

  it("shows the long ones only for the screen under the pointer or in focus", async () => {
    await open();
    expect(drawn()).toEqual(["Bag>Payment"]);
    fireEvent.pointerMove(screen.getByRole("button", { name: "Bag" }));
    expect(drawn()).toEqual(["Bag>Payment", "Bag>Done"]);
    fireEvent.pointerLeave(document.querySelector(".design-canvas")!);
    expect(drawn()).toEqual(["Bag>Payment"]);
    fireEvent.focusIn(screen.getByRole("button", { name: "Payment" }));
    expect(drawn()).toEqual(["Bag>Payment", "Payment>Bag"]);
  });
});
