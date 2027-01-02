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
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { StatusLineContext } from "@/components/ui/use-status-line";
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
    {
      id: "buy",
      title: "Buy a print",
      steps: ["Bag", "Payment", "Bag", "Done"],
    },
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

/** What the desktop was asked, and what the status line said. */
let asked: { command: string; args: Record<string, unknown> }[] = [];
const said = vi.fn();
let picture: unknown;
let chosen: string | null;

function backend(shown: unknown = design) {
  mockIPC((command, args) => {
    asked.push({ command, args: (args ?? {}) as Record<string, unknown> });
    if (command === "attachment_workspace_id") return "space";
    if (command === "plugin:dialog|save") return chosen;
    if (command === "save_design_picture") return true;
    if (command === "artifact_design")
      return { status: "ready", design: shown };
    if (command === "open_artifact_preview") return session;
    if (command === "design_picture") return picture;
    return null;
  });
}

async function open(shown: unknown = design) {
  backend(shown);
  render(
    <StatusLineContext
      value={{
        show: said,
        dismiss: () => {},
        setInset: () => {},
        setAbove: () => {},
      }}
    >
      <TestReads>
        <DesignViewer artifactId="a" versionId="v" />
      </TestReads>
    </StatusLineContext>,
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
  screen
    .getByRole("toolbar", { name: "Play" })
    .querySelector(".design-play-at")!.textContent;
const openScreens = () =>
  [...document.querySelectorAll("[data-screen][data-here]")].map((each) =>
    each.getAttribute("data-screen"),
  );

beforeEach(() => {
  room();
  asked = [];
  said.mockClear();
  picture = { status: "ready", url: "data:image/png;base64,cGF5" };
  chosen = "/tmp/Payment.png";
});
afterEach(() => {
  cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

describe("Play", () => {
  it("shows the screen's picture until its page has drawn", async () => {
    await open();
    click("Play");
    const cover = () => document.querySelector(".design-play-cover");
    await waitFor(() => expect(cover()?.querySelector("img")).toBeTruthy());
    fireEvent.load(document.querySelector(".design-play-stage iframe")!);
    await waitFor(() => expect(cover()).toBeNull());
    click("Next screen");
    expect(cover()).not.toBeNull();
  });

  it.each([0, 1, 2])(
    "is named Play, with a word that can leave, where there are %i flows",
    async (count) => {
      await open({
        ...design,
        flows: Array.from({ length: count }, (_, at) => ({
          ...design.flows[0]!,
          id: `f${at}`,
        })),
      });
      const button = screen.getByRole("button", { name: "Play" });
      expect(button.querySelector(".design-word")?.textContent).toBe("Play");
    },
  );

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
    // The menu does not take the keys back to its button.
    await act(() => new Promise((done) => setTimeout(done, 20)));
    expect(
      screen
        .getByRole("dialog", { name: "Play" })
        .contains(document.activeElement),
    ).toBe(true);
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

describe("the menu of a screen", () => {
  const copied: unknown[] = [];
  beforeEach(() => {
    copied.length = 0;
    vi.stubGlobal(
      "ClipboardItem",
      class {
        constructor(readonly items: Record<string, Promise<Blob>>) {}
      },
    );
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        write: async ([item]: [{ items: Record<string, Promise<Blob>> }]) => {
          for (const [type, blob] of Object.entries(item.items))
            copied.push([type, await (await blob).text()]);
        },
      },
    });
  });
  afterEach(() => vi.unstubAllGlobals());

  const screenOf = (name: string) => screen.getByRole("button", { name });
  const rows = async () =>
    (await screen.findAllByRole("menuitem")).map((each) => each.textContent);
  const pick = async (screenName: string, row: string) => {
    fireEvent.contextMenu(screenOf(screenName));
    fireEvent.click(await screen.findByRole("menuitem", { name: row }));
  };
  const all = [
    "Open↵",
    "Move",
    "Play from here",
    "Copy link",
    "Copy as picture",
    "Download",
  ];

  it("opens with the right button, the menu key, Shift+F10 and the … beside the name", async () => {
    await open();
    fireEvent.contextMenu(screenOf("Payment"));
    expect(await rows()).toEqual(all);
    const shut = async () => {
      fireEvent.keyDown(document.activeElement!, { key: "Escape" });
      await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    };
    await shut();
    for (const key of [
      { key: "ContextMenu" },
      { key: "F10", shiftKey: true },
    ]) {
      fireEvent.keyDown(screenOf("Payment"), key);
      expect(await rows()).toEqual(all);
      await shut();
    }
    fireEvent.keyDown(screenOf("More for Payment"), { key: "Enter" });
    expect(await rows()).toEqual(all);
    expect(screen.getByRole("menu").getAttribute("data-row-radius")).toBe(
      "segment",
    );
  });

  it("offers the open screen's menu to the menu key after a click", async () => {
    await open();
    fireEvent.click(screenOf("Payment"));
    fireEvent.keyDown(document.querySelector(".design-viewer")!, {
      key: "F10",
      shiftKey: true,
    });
    expect(await rows()).toEqual(all.slice(1));
  });

  it("plays from the screen", async () => {
    await open();
    await pick("Done", "Play from here");
    expect(bar()).toBe("Done4 of 4");
  });

  it("copies a link that names the version and the screen", async () => {
    const texts: string[] = [];
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        write: async ([item]: [{ items: Record<string, Promise<Blob>> }]) => {
          texts.push(await (await item.items["text/plain"]!).text());
        },
      },
    });
    await open();
    await pick("Payment", "Copy link");
    await waitFor(() =>
      expect(said).toHaveBeenCalledWith({
        message: "Copied a link to Payment",
      }),
    );
    expect(texts).toEqual(["<ticketd://artifact/space/a~v#screen=Payment>"]);
  });

  it("copies and saves the picture at twice the screen's size", async () => {
    await open();
    await pick("Payment", "Copy as picture");
    await waitFor(() =>
      expect(said).toHaveBeenCalledWith({
        message: "Copied Payment as a picture",
      }),
    );
    expect(copied).toEqual([["image/png", "pay"]]);
    await pick("Payment", "Download");
    await waitFor(() =>
      expect(said).toHaveBeenCalledWith({ message: "Saved Payment" }),
    );
    const saved = asked.find((each) => each.command === "save_design_picture");
    expect(saved!.args).toMatchObject({
      artifactId: "a",
      versionId: "v",
      screen: "Payment",
      width: 680,
      destination: "/tmp/Payment.png",
    });
  });

  it("says when no picture can be made", async () => {
    await open();
    picture = { status: "unavailable" };
    await pick("Empty", "Copy as picture");
    await waitFor(() =>
      expect(said).toHaveBeenCalledWith({
        message: "No picture can be made of Empty",
        tone: "error",
      }),
    );
    expect(copied).toEqual([]);
  });
});
