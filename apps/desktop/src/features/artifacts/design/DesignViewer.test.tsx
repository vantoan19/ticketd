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
import { DesignBoard } from "./canvas/DesignBoard";
import { ProposalContext } from "./canvas/proposal";
import { PicturePaneContext } from "./canvas/picture-pane";
import { lastDesignPlace } from "../last-place";
import { DesignViewer } from "./DesignViewer";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";
import type { ChangeSignal } from "@/lib/workspace-reads/change-signal";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  clearMocks();
});

const at_ = (hash: string) => ({ file: "index.html", query: "", hash });
const design = {
  screens: ["Bag", "Payment"].map((title) => ({
    id: title,
    title,
    width: 340,
    height: 648,
    destination: at_(title),
  })),
  states: [
    {
      id: "declined",
      title: "Card declined",
      screen: "Payment",
      destination: at_("declined"),
    },
  ],
  flows: [],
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

function backend(
  shown: unknown = design,
  picture: unknown = { status: "ready", url: "data:image/png;base64,AAAA" },
) {
  const asked: string[] = [];
  mockIPC((command) => {
    asked.push(command);
    if (command === "artifact_design")
      return { status: "ready", design: shown };
    if (command === "open_artifact_preview") return session;
    if (command === "design_picture") return picture;
    return null;
  });
  return asked;
}

const proposedBoard = {
  design: {
    ...design,
    screens: design.screens.map((each) => ({
      ...each,
      page: "",
      position: null,
    })),
    states: [],
    pages: [],
    sections: [],
    notes: [],
    controls: [],
    omitted: [],
  },
  session,
  screen: "Bag",
};

const viewer = (
  props: {
    screen?: string;
    page?: string;
    onPage?: (id: string) => void;
  } = {},
) => (
  <TestReads>
    <DesignViewer artifactId="a" versionId="v" {...props} />
  </TestReads>
);
const pages = () =>
  [...document.querySelectorAll("iframe.design-page")].map((frame) =>
    frame.getAttribute("src"),
  );
const canvas = () => document.querySelector<HTMLElement>(".design-canvas")!;
const zoom = () => Number(canvas().dataset.zoom);
const openScreens = () =>
  [...document.querySelectorAll("[data-screen][data-here]")].map((each) =>
    each.getAttribute("data-screen"),
  );

describe("a Design on its canvas", () => {
  beforeEach(room);
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("opens on the screen of a list that has only one", async () => {
    backend({ ...design, screens: design.screens.slice(0, 1), states: [] });
    render(viewer());
    await waitFor(() => expect(openScreens()).toEqual(["Bag"]));
  });

  it("keeps each picture while a version that arrived has no new one yet", async () => {
    const asked: string[] = [];
    mockIPC((command, args) => {
      if (command === "artifact_design") return { status: "ready", design };
      if (command === "open_artifact_preview") return session;
      if (command !== "design_picture") return null;
      const next = JSON.stringify(args).includes('"w"');
      if (next) asked.push(command);
      return next
        ? { status: "later" }
        : { status: "ready", url: "data:image/png;base64,AAAA" };
    });
    const at = (versionId: string) => (
      <TestReads>
        <DesignViewer artifactId="a" versionId={versionId} />
      </TestReads>
    );
    const shown = () => document.querySelectorAll("[data-screen] img");
    const { rerender } = render(at("v"));
    await waitFor(() => expect(shown()).toHaveLength(3));

    rerender(at("w"));
    await waitFor(() => expect(asked).not.toHaveLength(0));
    // Past the rest the time line waits for, with every answer in.
    await act(() => new Promise((done) => setTimeout(done, 500)));
    expect(shown()).toHaveLength(3);
  });

  it("shows the ordinary preview and opens nothing without a usable list", async () => {
    const asked: string[] = [];
    mockIPC((command) => {
      asked.push(command);
      return { status: "none" };
    });
    render(
      <TestReads>
        <DesignViewer artifactId="a" versionId="v" fallback={<p>Plain</p>} />
      </TestReads>,
    );
    await screen.findByText("Plain");
    expect(asked.filter((command) => !command.startsWith("plugin:"))).toEqual([
      "artifact_design",
    ]);
  });

  it("stands every screen and state as a picture, and runs only the one opened", async () => {
    backend();
    render(viewer());
    await screen.findByRole("button", { name: "Card declined" });
    await waitFor(() =>
      expect(document.querySelectorAll("[data-screen] img")).toHaveLength(3),
    );
    expect(pages()).toEqual([]);
    const all = zoom();

    fireEvent.click(screen.getByRole("button", { name: "Payment" }));
    expect(openScreens()).toEqual(["Payment"]);
    expect(zoom()).toBeGreaterThan(all);
    screen.getByRole("button", { name: "Screens: Payment" });
    await waitFor(() => expect(pages()).toEqual([`${session.url}#Payment`]));
    // The picture stays under the page until it has drawn.
    expect(
      document.querySelector('[data-screen="Payment"] img'),
    ).not.toBeNull();

    fireEvent.keyDown(canvas(), { key: "Escape" });
    expect(openScreens()).toEqual([]);
    expect(zoom()).toBe(all);
    await waitFor(() => expect(pages()).toEqual([]));
  });

  it("returns to where you were, not to everything", async () => {
    backend();
    render(viewer());
    await screen.findByRole("button", { name: "Bag" });
    fireEvent.wheel(canvas(), { deltaX: 40, deltaY: 30 });
    const before = document.querySelector<HTMLElement>(".react-flow__viewport")!
      .style.transform;
    fireEvent.click(screen.getByRole("button", { name: "Bag" }));
    fireEvent.keyDown(canvas(), { key: "Escape" });
    expect(
      document.querySelector<HTMLElement>(".react-flow__viewport")!.style
        .transform,
    ).toBe(before);
  });

  it("returns to where you were after zooming into a screen", async () => {
    // So many screens that all of them fitted are too small to be at one.
    backend({
      flows: [],
      states: [],
      screens: Array.from({ length: 12 }, (_, at) => ({
        id: `s${at}`,
        title: `Screen ${at}`,
        width: 340,
        height: 648,
        destination: at_(`s${at}`),
      })),
    });
    render(viewer());
    await screen.findByRole("button", { name: "Screen 0" });
    const view = () =>
      document.querySelector<HTMLElement>(".react-flow__viewport")!.style
        .transform;
    fireEvent.wheel(canvas(), { deltaX: 40, deltaY: 30 });
    const before = { view: view(), zoom: zoom() };
    // The pointer rests on the middle of a screen beside the middle of the view.
    const pixels = (element: Element) =>
      (element as HTMLElement).style.transform.match(/-?[\d.]+/g)!.map(Number);
    const [x, y, z] = pixels(document.querySelector(".react-flow__viewport")!);
    const [left, top] = pixels(
      document
        .querySelector('[data-screen="s5"]')!
        .closest(".react-flow__node")!,
    );
    const pointer = {
      clientX: x! + (left! + 170) * z!,
      clientY: y! + (top! + 324) * z!,
    };
    // One zoom in several steps, as fingers or a wheel make it.
    for (let step = 0; step < 8; step++)
      fireEvent.wheel(canvas(), {
        deltaY: -100,
        ctrlKey: true,
        ...pointer,
      });
    // From too far out to be at a screen to close enough.
    expect(before.zoom).toBeLessThan(50);
    expect(zoom()).toBeGreaterThanOrEqual(50);
    expect(openScreens()).toEqual(["s5"]);
    fireEvent.keyDown(canvas(), { key: "Escape" });
    expect(view()).toBe(before.view);
  });

  it("zooms with Ctrl and wheel, moves with the wheel, and fits again with 0", async () => {
    backend();
    render(viewer());
    await screen.findByRole("button", { name: "Bag" });
    const all = zoom();
    fireEvent.wheel(canvas(), { deltaY: -100, ctrlKey: true });
    expect(zoom()).toBeGreaterThan(all);
    fireEvent.keyDown(canvas(), { key: "0" });
    expect(zoom()).toBe(all);
    fireEvent.wheel(canvas(), { deltaY: 100 });
    expect(zoom()).toBe(all);
  });

  it("stays at a screen when something is chosen in a menu", async () => {
    backend();
    render(viewer({ screen: "declined" }));
    await screen.findByRole("button", { name: "Screens: Card declined" });
    fireEvent.keyDown(screen.getByRole("button", { name: "Zoom" }), {
      key: "Enter",
    });
    fireEvent.click(await screen.findByRole("menuitem", { name: "Zoom in" }));
    expect(openScreens()).toEqual(["declined"]);
  });

  it("keeps a name's size while a zoom is still moving", async () => {
    backend();
    render(viewer());
    await screen.findByRole("button", { name: "Screens: All screens" });
    fireEvent.wheel(canvas(), { deltaY: -300, ctrlKey: true });
    const name = canvas().querySelector<HTMLElement>(".design-screen-name")!;
    expect(canvas().dataset.moving).toBe("");
    expect((Number(name.style.scale) * zoom()) / 100).toBeCloseTo(1, 1);
  });

  it("moves the view without drawing the canvas or a screen again", async () => {
    // Asked for again each time the canvas, or a screen's name, is drawn.
    const between = vi.fn(() => null);
    const besideName = vi.fn(() => null);
    render(
      <TestReads>
        <DesignBoard
          design={{
            flows: [],
            screens: design.screens.map((each) => ({
              ...each,
              page: "",
              position: null,
            })),
            states: design.states.map((each) => ({
              ...each,
              page: "",
              position: null,
            })),
            pages: [],
            sections: [],
            notes: [],
            controls: [],
            omitted: [],
          }}
          session={null}
          pictures={null}
          incomplete={false}
          slots={{ between: [between], besideName }}
        />
      </TestReads>,
    );
    await screen.findByRole("button", { name: "Bag" });
    const viewport = () =>
      document.querySelector<HTMLElement>(".react-flow__viewport")!.style
        .transform;
    const before = { zoom: zoom(), transform: viewport() };
    between.mockClear();
    besideName.mockClear();

    fireEvent.wheel(canvas(), { deltaX: 40, deltaY: 30 });
    fireEvent.wheel(canvas(), { deltaY: 100, ctrlKey: true });

    expect(zoom()).toBeLessThan(before.zoom);
    expect(viewport()).not.toBe(before.transform);
    screen.getByText(`${zoom()}%`);
    expect(between).not.toHaveBeenCalled();
    expect(besideName).not.toHaveBeenCalled();
  });

  it("opens at the screen a link names", async () => {
    backend();
    render(viewer({ screen: "declined" }));
    await screen.findByRole("button", { name: "Screens: Card declined" });
    expect(openScreens()).toEqual(["declined"]);
  });

  const twelve = {
    screens: Array.from({ length: 12 }, (_, at) => ({
      id: `s${at}`,
      title: `Screen ${at}`,
      width: 340,
      height: 648,
      destination: at_(`s${at}`),
    })),
    states: [],
    flows: [],
  };

  it("counts only the pictures in sight in the overview", async () => {
    backend(twelve, { status: "later" });
    render(viewer());
    await screen.findByRole("button", { name: "Screen 0" });
    fireEvent.wheel(canvas(), { deltaY: -100, ctrlKey: true });
    fireEvent.wheel(canvas(), { deltaY: -100, ctrlKey: true });
    const counted = await screen.findByText(
      /^0 of \d+ pictures ready$/,
      {},
      { timeout: 3000 },
    );
    expect(Number(counted.textContent.split(" ")[2])).toBeLessThan(12);
    screen.getByRole("button", { name: "Show all" });
  });

  it("says nothing about pictures over a screen that is open", async () => {
    backend(twelve, { status: "later" });
    render(viewer({ screen: "s5" }));
    await screen.findByRole("button", { name: "Screens: Screen 5" });
    // Longer than it takes the count to be worth a word.
    await act(() => new Promise((done) => setTimeout(done, 2_200)));
    expect(screen.queryByText(/pictures ready/)).toBeNull();
  });

  it("opens a screen from the list at the top", async () => {
    backend();
    render(viewer());
    fireEvent.keyDown(
      await screen.findByRole("button", { name: "Screens: All screens" }),
      { key: "Enter" },
    );
    fireEvent.click(
      await screen.findByRole("menuitem", { name: /Card declined/ }),
    );
    expect(openScreens()).toEqual(["declined"]);
  });

  it.each([
    ["unavailable", "No picture of this screen."],
    ["stuck", "This page stopped responding. Play still runs it."],
    ["leaves", "This page leaves by itself. Play still runs it."],
    ["absent", "Not available on this computer"],
  ])(
    "says of a screen that is %s so, and starts no page by itself",
    async (status, sentence) => {
      backend(design, { status });
      render(viewer());

      await waitFor(() =>
        expect(screen.getAllByText(sentence).length).toBeGreaterThan(0),
      );
      // Time for a page to be started, were one to be.
      await act(() => new Promise((done) => setTimeout(done, 50)));
      expect(pages()).toEqual([]);
    },
  );

  it("shows a picture the disk did not take, and says why", async () => {
    const warning = "ticketd can't keep pictures: the disk is full.";
    backend(design, {
      status: "ready",
      url: "data:image/png;base64,AAAA",
      warning,
    });
    render(viewer());

    await screen.findByText(warning);
  });

  it("keeps the first row below the notice that pictures cannot be kept", async () => {
    const warning = "ticketd can't keep pictures: the disk is full.";
    // Tall screens, so that the height decides how far they are seen from.
    const tall = {
      ...design,
      screens: design.screens.map((each) => ({ ...each, height: 1400 })),
    };
    backend(tall, {
      status: "ready",
      url: "data:image/png;base64,AAAA",
      warning,
    });
    render(viewer());
    await screen.findByText(warning);

    const moved = (element: HTMLElement) =>
      element.style.transform.match(/-?[\d.]+/g)!.map(Number);
    const [, y, z] = moved(
      document.querySelector<HTMLElement>(".react-flow__viewport")!,
    );
    const rows = [
      ...document.querySelectorAll<HTMLElement>(".react-flow__node"),
    ].map((node) => moved(node)[1]!);
    expect(y! + Math.min(...rows) * z!).toBeGreaterThanOrEqual(112);
  });

  it("runs at most four pages where there are no pictures", async () => {
    const many = {
      screens: Array.from({ length: 6 }, (_, at) => ({
        id: `s${at}`,
        title: `Screen ${at}`,
        width: 340,
        height: 648,
        destination: at_(`s${at}`),
      })),
      states: [],
      flows: [],
    };
    backend(many, { status: "unsupported" });
    render(viewer());
    await waitFor(() => expect(pages()).toHaveLength(4));
    // A scroll bar would take room that the picture does not.
    expect(
      document.querySelector("iframe.design-page")?.getAttribute("scrolling"),
    ).toBe("no");
  });

  it("stops counting pictures when another version shows the same ones", async () => {
    backend();
    const { rerender } = render(viewer());
    await waitFor(() =>
      expect(document.querySelectorAll("[data-screen] img")).toHaveLength(3),
    );
    rerender(
      <TestReads>
        <DesignViewer artifactId="a" versionId="v2" />
      </TestReads>,
    );
    // Longer than it takes the count to be worth a word.
    await act(() => new Promise((done) => setTimeout(done, 2_200)));
    expect(screen.queryByText(/pictures ready/)).toBeNull();
  });

  it("stands a screen opened from the search in the middle", async () => {
    // Wide enough that a panel at the right would push the screen aside.
    backend({
      screens: Array.from({ length: 40 }, (_, at) => ({
        id: `s${at}`,
        title: `Screen ${at}`,
        width: 800,
        height: 500,
        destination: at_(`s${at}`),
      })),
      states: [],
      flows: [],
    });
    render(viewer());
    const find = await screen.findByRole("searchbox", {
      name: "Find a screen",
    });
    fireEvent.change(find, { target: { value: "screen 37" } });
    fireEvent.keyDown(find, { key: "Enter" });
    const world = () =>
      document.querySelector<HTMLElement>(".react-flow__viewport")!.style
        .transform;
    const fromList = world();
    // Where a click puts it, with no search over the canvas.
    fireEvent.keyDown(canvas(), { key: "Escape" });
    fireEvent.click(screen.getByRole("button", { name: "Screen 37" }));
    expect(world()).toBe(fromList);
  });

  it("searches a large Design and opens what was found", async () => {
    const many = {
      screens: Array.from({ length: 40 }, (_, at) => ({
        id: `s${at}`,
        title: `Screen ${at}`,
        width: 340,
        height: 648,
        destination: at_(`s${at}`),
      })),
      states: [],
      flows: [],
    };
    backend(many);
    render(viewer());
    const box = { name: "Find a screen" };
    await screen.findByRole("searchbox", box);
    // The search comes back with All screens and leaves the keys on the screen.
    const left = document.querySelector<HTMLElement>(
      '[data-screen="s3"] .design-screen-pick',
    )!;
    left.focus();
    fireEvent.click(left);
    expect(screen.queryByRole("searchbox")).toBeNull();
    fireEvent.keyDown(left, { key: "Escape" });
    const find = screen.getByRole("searchbox", box);
    expect(document.activeElement).toBe(left);
    fireEvent.change(find, { target: { value: "screen 37" } });
    fireEvent.keyDown(find, { key: "Enter" });
    expect(openScreens()).toEqual(["s37"]);
    expect(screen.queryByRole("searchbox")).toBeNull();
    // The panel took the focused field with it; the keys still work.
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    expect(openScreens()).toEqual([]);
  });
});

/** Where a screen stands on the glass: the view and its node together. */
function glass(id: string) {
  const read = (element: Element) =>
    (element as HTMLElement).style.transform.match(/-?[\d.]+/g)!.map(Number);
  const [x, y, z] = read(document.querySelector(".react-flow__viewport")!);
  const [left, top] = read(
    document.querySelector(`.react-flow__node[data-id="${id}"]`)!,
  );
  return {
    x: Math.round(x! + left! * z!),
    y: Math.round(y! + top! * z!),
    z: z!,
  };
}

/** Whether any screen is on the glass of 1000 by 800. */
const anyInSight = (screens: { id: string }[] = design.screens) =>
  screens.some(({ id }) => {
    const { x, y, z } = glass(id);
    return x < 1000 && x + 340 * z > 0 && y < 800 && y + 648 * z > 0;
  });

describe("the canvas whatever the app does", () => {
  beforeEach(room);
  const plain = window.ResizeObserver;
  afterEach(() => {
    cleanup();
    clearMocks();
    vi.restoreAllMocks();
    window.ResizeObserver = plain;
  });

  /** A desktop whose draft can arrange every screen anew. */
  function arranged() {
    let far: { x: number; y: number } | null = null;
    mockIPC((command) => {
      // No state: the draft below moves the screens, and a state left behind
      // would count as a screen in sight.
      if (command === "artifact_design")
        return { status: "ready", design: { ...design, states: [] } };
      if (command === "open_artifact_preview") return session;
      if (command === "design_hand")
        return (
          far && {
            artifact_id: "a",
            version_id: "v",
            version_number: 1,
            carried_from: null,
            choices: [],
            by: null,
            was: {},
            buttons: [],
            redo: false,
            steps: [
              design.screens.map(({ id }, index) => ({
                kind: "move",
                thing: "screen",
                id,
                from: null,
                to: { x: far!.x + index * 420, y: far!.y },
              })),
            ],
          }
        );
      return null;
    });
    const signal = fakeChangeSignal();
    return {
      signal,
      async arrange(x: number, y: number) {
        const before = document.querySelector<HTMLElement>(
          '.react-flow__node[data-id="Payment"]',
        )!.style.transform;
        far = { x, y };
        act(() => signal.change());
        await waitFor(() =>
          expect(
            document.querySelector<HTMLElement>(
              '.react-flow__node[data-id="Payment"]',
            )!.style.transform,
          ).not.toBe(before),
        );
      },
    };
  }

  const shown = async (signal: ChangeSignal, screenId?: string) => {
    render(
      <TestReads signal={signal}>
        <DesignViewer artifactId="a" versionId="v" screen={screenId} />
      </TestReads>,
    );
    await screen.findByRole("button", { name: "Payment" });
  };

  it("keeps the open screen where it stands when the screens are arranged anew", async () => {
    const desk = arranged();
    await shown(desk.signal, "Payment");
    const before = glass("Payment");

    await desk.arrange(2000, 3000);

    expect(glass("Payment")).toEqual(before);
  });

  it("keeps a screen in sight, also on the way back to where you were", async () => {
    const desk = arranged();
    await shown(desk.signal);
    fireEvent.wheel(canvas(), { deltaX: 40, deltaY: 30 });
    await desk.arrange(20_000, 30_000);
    expect(anyInSight()).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "Bag" }));
    await desk.arrange(0, 0);
    fireEvent.keyDown(canvas(), { key: "Escape" });
    expect(openScreens()).toEqual([]);
    expect(anyInSight()).toBe(true);
  });

  it("keeps the overview in place when another writer's notice appears", async () => {
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(660);
    backend({ ...design, states: [] });
    const checkout = (changed: boolean) => (
      <ProposalContext.Provider
        value={changed ? { over: <p>Checkout changed</p> } : null}
      >
        {viewer()}
      </ProposalContext.Provider>
    );
    const { rerender } = render(checkout(false));
    await screen.findByRole("button", { name: "Payment" });
    const before = glass("Payment");

    rerender(checkout(true));
    await screen.findByText("Checkout changed");
    expect(glass("Payment")).toEqual(before);
  });

  it("returns to the screen left behind a competing save preview", async () => {
    backend();
    const checkout = (preview: boolean) => (
      <ProposalContext.Provider
        value={preview ? { over: null, shown: proposedBoard } : null}
      >
        {viewer()}
      </ProposalContext.Provider>
    );
    const { rerender } = render(checkout(false));
    fireEvent.click(await screen.findByRole("button", { name: "Payment" }));
    await waitFor(() => expect(openScreens()).toEqual(["Payment"]));
    const before = glass("Payment");

    rerender(checkout(true));
    await waitFor(() => expect(openScreens()).toEqual(["Bag"]));
    rerender(checkout(false));
    await waitFor(() => expect(openScreens()).toEqual(["Payment"]));
    expect(glass("Payment")).toEqual(before);
  });

  it("remembers an overview pan even when review starts before it rests", async () => {
    backend();
    const checkout = (preview: boolean) => (
      <ProposalContext.Provider
        value={preview ? { over: null, shown: proposedBoard } : null}
      >
        {viewer()}
      </ProposalContext.Provider>
    );
    const { rerender } = render(checkout(false));
    await screen.findByRole("button", { name: "Payment" });
    const before = glass("Payment");
    fireEvent.wheel(canvas(), { deltaX: 40, deltaY: 30 });
    const moved = glass("Payment");
    expect(moved).not.toEqual(before);
    rerender(checkout(true));
    await waitFor(() => expect(openScreens()).toEqual(["Bag"]));
    rerender(checkout(false));
    await waitFor(() => expect(glass("Payment")).toEqual(moved));
  });

  it("keeps a screen in sight when a smaller room leaves it behind", async () => {
    const resized = new Set<() => void>();
    window.ResizeObserver = class {
      constructor(private told: ResizeObserverCallback) {}
      observe(element: Element) {
        // React Flow's own observer of its nodes needs what jsdom lacks.
        if (!element.classList.contains("react-flow__node"))
          resized.add(() => this.told([], this));
      }
      unobserve() {}
      disconnect() {}
    };
    await shown(arranged().signal);
    // Leave the first screen at the right edge, beyond the smaller window.
    // At the left edge the 120px limit is unchanged after resizing.
    fireEvent.wheel(canvas(), { deltaX: -5_000, deltaY: 0 });
    const before = glass("Bag");

    expect(before.x).toBeGreaterThan(650);
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(300);
    act(() => resized.forEach((tell) => tell()));

    const after = glass("Bag");
    expect(after).not.toEqual(before);
    expect(after.x).toBeLessThan(300);
    expect(after.x + 340 * after.z).toBeGreaterThan(0);
  });

  it("keeps a screen in sight when a version drops the one in front", async () => {
    const without = { ...design, screens: [design.screens[1]!], states: [] };
    mockIPC((command, input) => {
      if (command === "artifact_design")
        return {
          status: "ready",
          design:
            (input as { versionId: string }).versionId === "v"
              ? { ...design, states: [] }
              : without,
        };
      if (command === "open_artifact_preview") return session;
      return null;
    });
    const version = (versionId: string) => (
      <TestReads>
        <DesignViewer artifactId="a" versionId={versionId} />
      </TestReads>
    );
    const { rerender } = render(version("v"));
    await screen.findByRole("button", { name: "Payment" });
    // Only the left edge of the first screen is left, at the right of the glass.
    fireEvent.wheel(canvas(), { deltaX: -5_000, deltaY: 0 });
    expect(glass("Payment").x).toBeGreaterThan(1000);

    rerender(version("v2"));
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Bag" })).toBeNull(),
    );

    expect(anyInSight(without.screens)).toBe(true);
  });

  it("stops moving when the release of a drag was lost", async () => {
    await shown(arranged().signal);
    const before = glass("Payment");
    fireEvent.pointerDown(canvas(), { button: 0, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(canvas(), { clientX: 400, clientY: 500, buttons: 0 });
    expect(glass("Payment")).toEqual(before);
  });
});

const placed = (id: string, page: string) => ({
  id,
  title: id,
  width: 340,
  height: 648,
  destination: at_(id),
  page,
});
const paged = {
  pages: [
    { id: "shop", title: "Shop" },
    { id: "trouble", title: "Trouble" },
  ],
  screens: [placed("Bag", "shop"), placed("Declined", "trouble")],
  states: [],
  flows: [{ id: "f", title: "Fail", steps: ["Bag", "Declined"] }],
  notes: [
    { id: "n", text: "Test with <b>five</b> shoppers.", page: "trouble" },
  ],
};
/** Two screens of one page, one leading to the other. */
const flowing = {
  screens: [placed("Bag", "shop"), placed("Declined", "shop")],
  states: [],
  flows: [{ id: "f", title: "Fail", steps: ["Bag", "Declined"] }],
  pages: [{ id: "shop", title: "Shop" }],
  notes: [],
};
const stood = () =>
  [...document.querySelectorAll("[data-screen]")].map((each) =>
    each.getAttribute("data-screen"),
  );
const choose = async (menu: string, item: RegExp) => {
  fireEvent.keyDown(await screen.findByRole("button", { name: menu }), {
    key: "Enter",
  });
  fireEvent.click(await screen.findByRole("menuitem", { name: item }));
};

describe("a Design with pages", () => {
  beforeEach(room);
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("shows one page at a time, its notes as text only, and says where you are", async () => {
    backend(paged);
    const at: string[] = [];
    render(viewer({ onPage: (id) => at.push(id) }));
    await screen.findByRole("button", { name: "Page: Shop" });
    expect(stood()).toEqual(["Bag"]);
    expect(screen.queryByRole("note")).toBeNull();

    await choose("Page: Shop", /Trouble/);
    expect(stood()).toEqual(["Declined"]);
    const note = screen.getByRole("note", {
      name: "Note: Test with <b>five</b> shoppers.",
    });
    expect(note.textContent).toBe("Test with <b>five</b> shoppers.");
    expect(note.querySelector("b")).toBeNull();
    note.focus();
    expect(document.activeElement).toBe(note);
    expect(at).toEqual(["shop", "trouble"]);
  });

  it("opens the page of the screen a link names, else the page you left", async () => {
    backend(paged);
    render(viewer({ screen: "Declined", page: "shop" }));
    await screen.findByRole("button", { name: "Page: Trouble" });
    expect(openScreens()).toEqual(["Declined"]);
    cleanup();
    render(viewer({ page: "trouble" }));
    await screen.findByRole("button", { name: "Page: Trouble" });
    expect(openScreens()).toEqual([]);
  });

  it("returns to the page left behind a preview even after following a page link", async () => {
    backend(paged);
    const checkout = (preview: boolean) => (
      <ProposalContext.Provider
        value={preview ? { over: null, shown: proposedBoard } : null}
      >
        {viewer({ page: "shop" })}
      </ProposalContext.Provider>
    );
    const { rerender } = render(checkout(false));
    await choose("Page: Shop", /Trouble/);
    await screen.findByRole("button", { name: "Page: Trouble" });
    expect(openScreens()).toEqual([]);
    rerender(checkout(true));
    await waitFor(() => expect(openScreens()).toEqual(["Bag"]));
    rerender(checkout(false));
    await screen.findByRole("button", { name: "Page: Trouble" });
    expect(stood()).toEqual(["Declined"]);
    expect(openScreens()).toEqual([]);
  });

  it("lists every page's screens and goes to the one picked", async () => {
    backend(paged);
    render(viewer());
    await choose("Screens: All screens", /Declined/);
    await screen.findByRole("button", { name: "Page: Trouble" });
    expect(openScreens()).toEqual(["Declined"]);
  });

  it("switches the page when Play leads to another one, and stays there", async () => {
    backend(paged);
    render(viewer({ screen: "Declined" }));
    await waitFor(() => expect(pages()).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    // The flow's step before lives on the first page.
    fireEvent.click(screen.getByRole("button", { name: "Screen before" }));
    screen.getByRole("button", { name: "Page: Shop" });
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    screen.getByRole("button", { name: "Page: Shop" });
    expect(stood()).toEqual(["Bag"]);
  });

  it("shows no page switcher for one page", async () => {
    backend();
    render(viewer());
    await screen.findByRole("button", { name: "Card declined" });
    expect(screen.queryByRole("button", { name: /^Page:/ })).toBeNull();
  });

  it("names what was left out of the list, with the line and the fix", async () => {
    backend({
      ...design,
      omitted: [
        {
          list: "screens",
          entry: "declined",
          place: 7,
          name: "Refused",
          line: 12,
          problem: "Refused points to '../x.html', which is not a page.",
          fix: "Name an HTML file that is part of this Design.",
          left_out: true,
        },
      ],
    });
    render(viewer());
    await screen.findByText("One screen was left out");
    screen.getByText(
      "Refused points to '../x.html', which is not a page. The other 3 screens are ready.",
    );
    const show = screen.getByRole("button", { name: "Show entry" });
    show.focus();
    fireEvent.click(show);
    screen.getByText("Screen 7 · ticketd-design.json, line 12");
    screen.getByText("Name an HTML file that is part of this Design.");
    // The keys stay with the canvas, and Esc closes the entries first.
    expect(document.activeElement).not.toBe(document.body);
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    expect(screen.queryByRole("region", { name: "Refused" })).toBeNull();
    const dismiss = screen.getByRole("button", { name: "Dismiss" });
    dismiss.focus();
    fireEvent.click(dismiss);
    expect(screen.queryByText("One screen was left out")).toBeNull();
    expect(document.activeElement).not.toBe(document.body);
  });

  it("opens the entries of what was left out in place of the search, and back", async () => {
    const many = Array.from({ length: 31 }, (_, index) => ({
      ...design.screens[0]!,
      id: `s${index}`,
      title: `Screen ${index}`,
    }));
    backend({
      ...design,
      screens: many,
      states: [],
      flows: [],
      omitted: [
        {
          list: "screens",
          entry: "declined",
          place: 32,
          name: "Refused",
          line: 40,
          problem: "Refused has no title.",
          fix: "Add one.",
          left_out: true,
        },
      ],
    });
    render(viewer());
    await screen.findByRole("searchbox");
    const view = () =>
      document.querySelector<HTMLElement>(".react-flow__viewport")!.style
        .transform;
    const beside = view();
    fireEvent.click(screen.getByRole("button", { name: "Show entry" }));
    expect(screen.queryByRole("searchbox")).toBeNull();
    // The entries take the search's room too: nothing moves under them.
    expect(view()).toBe(beside);
    fireEvent.click(
      screen.getByRole("button", { name: "Screens: All screens" }),
    );
    screen.getByRole("searchbox");
    expect(screen.queryByRole("region", { name: "Refused" })).toBeNull();
  });
});

describe("the preview beside the library", () => {
  beforeEach(room);
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("draws where the screens lead", async () => {
    backend(flowing);
    render(
      <PicturePaneContext.Provider value={{ open: () => {} }}>
        {viewer()}
      </PicturePaneContext.Provider>,
    );

    await waitFor(() =>
      expect(document.querySelector("[data-arrow]")).not.toBeNull(),
    );
  });
});

const MINUTE = 60_000;

/** A desktop whose previews end after 30 idle minutes, as the real one does. */
function previewBackend(shown: typeof design = design) {
  const desktop = {
    opened: 0,
    usedAt: 0,
    renewals: 0,
    closed: [] as string[],
    /** The preview ended without the viewer: the computer slept, for one. */
    ended: false,
    removed: false,
    token: () => String(desktop.opened).repeat(64),
    live: () => !desktop.ended && Date.now() - desktop.usedAt < 30 * MINUTE,
  };
  mockIPC((command, args) => {
    const { token } = (args ?? {}) as { token?: string };
    if (command === "artifact_design")
      return { status: "ready", design: shown };
    if (command === "design_picture")
      return { status: "ready", url: "data:image/png;base64,AAAA" };
    if (command === "open_artifact_preview") {
      if (desktop.removed)
        throw { code: "failed", message: "its File was removed" };
      desktop.opened += 1;
      desktop.usedAt = Date.now();
      desktop.ended = false;
      return {
        ...session,
        url: `${session.origin}/p/${desktop.token()}/index.html`,
        token: desktop.token(),
      };
    }
    if (command === "renew_html_preview") {
      desktop.renewals += 1;
      if (desktop.removed || token !== desktop.token() || !desktop.live())
        return false;
      desktop.usedAt = Date.now();
      return true;
    }
    if (command === "close_html_preview") desktop.closed.push(token!);
    return null;
  });
  return desktop;
}

const wait = (minutes: number) =>
  act(() => vi.advanceTimersByTimeAsync(minutes * MINUTE));

describe("an imported canvas", () => {
  beforeEach(room);
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("names what each screen lacks, on the screen and above the canvas", async () => {
    backend({
      ...design,
      missing: [
        {
          screen: "Payment",
          files: ["ds/shop/tokens.css", "fonts/a.woff2"],
          components: ["Shop.Icon"],
        },
      ],
    });
    render(
      <TestReads>
        <DesignViewer artifactId="a" versionId="v" member="shop.zip" />
      </TestReads>,
    );
    await screen.findByText("Two files are missing from this ZIP");
    screen.getByText("Bag is ready.");
    // Once on the screen, and once on its state.
    expect(
      screen.getAllByText("Missing ds/shop/tokens.css, fonts/a.woff2 +1"),
    ).toHaveLength(2);
    expect(
      document.querySelector('[data-screen="Bag"] .design-screen-missing'),
    ).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Show files" }));
    screen.getByRole("region", { name: "Missing" });
    screen.getByText("ds/shop/tokens.css");
    screen.getByText("Shop.Icon");
    fireEvent.click(screen.getByRole("button", { name: "Close Missing" }));
    screen.getByText("Two files are missing from this ZIP");
  });
});

describe("an open DesignViewer", () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    room();
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  const open = async () => {
    const view = render(viewer());
    fireEvent.click(
      await screen.findByRole("button", { name: "Card declined" }),
    );
    await waitFor(() => expect(pages()).toHaveLength(1));
    return view;
  };

  it("addresses a page in a folder part by part, also while playing", async () => {
    const file = "pages/pay #1.html";
    previewBackend({
      ...design,
      screens: design.screens.map((each) => ({
        ...each,
        destination: { ...each.destination, file },
      })),
      states: [],
    });
    render(viewer());
    fireEvent.click(await screen.findByRole("button", { name: "Bag" }));
    const address = `${session.origin}/p/${"1".repeat(64)}/pages/pay%20%231.html`;
    await waitFor(() => expect(pages()).toEqual([`${address}#Bag`]));
    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    expect(
      document.querySelector(".design-play-stage iframe")!.getAttribute("src"),
    ).toBe(`${address}#Bag`);
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    expect(document.querySelector(".design-play-stage")).toBeNull();
  });

  it("keeps its preview past 30 minutes and lets it end once closed", async () => {
    const desktop = previewBackend();
    const view = await open();
    const [page] = pages();
    await wait(120);
    expect(desktop.live()).toBe(true);
    expect(desktop.opened).toBe(1);
    expect(pages()).toEqual([page]);
    view.unmount();
    const renewals = desktop.renewals;
    await wait(120);
    expect(desktop.renewals).toBe(renewals);
    expect(desktop.closed).toContain(desktop.token());
  });

  it("opens a new preview at the same screen when the old one ended", async () => {
    const desktop = previewBackend();
    await open();
    desktop.ended = true;
    await wait(10);
    expect(desktop.opened).toBe(2);
    expect(pages()).toEqual([
      `${session.origin}/p/${"2".repeat(64)}/index.html#declined`,
    ]);
    screen.getByRole("button", { name: "Screens: Card declined" });
  });

  it("stays closed and says so once its File was removed", async () => {
    const desktop = previewBackend();
    await open();
    desktop.removed = true;
    await wait(10);
    screen.getByText("Couldn't open this Design");
    screen.getByText(/no longer available/);
    expect(pages()).toEqual([]);
    const renewals = desktop.renewals;
    await wait(120);
    expect(desktop.renewals).toBe(renewals);
    expect(desktop.opened).toBe(1);
  });

  it("drops its pages as soon as the Workspace says their File is gone", async () => {
    const desktop = previewBackend();
    // Inside the reads, which would otherwise say what has changed.
    const changed = (change: number) => (
      <TestReads>
        <WorkspaceChangeProvider value={change}>
          <DesignViewer artifactId="a" versionId="v" />
        </WorkspaceChangeProvider>
      </TestReads>
    );
    const view = render(changed(0));
    fireEvent.click(await screen.findByRole("button", { name: "Bag" }));
    await waitFor(() => expect(pages()).not.toEqual([]));
    desktop.removed = true;
    view.rerender(changed(1));
    await screen.findByText(/no longer available/);
    expect(pages()).toEqual([]);
    expect(desktop.opened).toBe(1);
  });
});

const pick = (name: string) => screen.getByRole("button", { name });
const key = (target: Element, name: string, shiftKey = false) =>
  fireEvent.keyDown(target, { key: name, shiftKey });

describe("a Design by keyboard", () => {
  beforeEach(() => {
    room();
    localStorage.clear();
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("walks the screens in reading order, opens with Enter and steps back", async () => {
    backend();
    render(viewer());
    await screen.findByRole("button", { name: "Bag" });
    screen.getByRole("group", { name: "Canvas, 3 screens" });
    const root = document.querySelector<HTMLElement>(".design-viewer")!;
    root.focus();

    key(root, "Tab");
    expect(document.activeElement).toBe(pick("Bag"));
    // Only the screen reached is in the Tab order.
    expect(pick("Bag").tabIndex).toBe(0);
    expect(pick("Payment").tabIndex).toBe(-1);
    key(document.activeElement!, "Tab");
    expect(document.activeElement).toBe(pick("Payment"));
    key(document.activeElement!, "ArrowLeft");
    expect(document.activeElement).toBe(pick("Bag"));

    // Enter on a screen's button is a click.
    fireEvent.click(pick("Bag"));
    expect(openScreens()).toEqual(["Bag"]);
    screen.getByText("Bag opened");
    key(pick("Bag"), "ArrowRight");
    expect(openScreens()).toEqual(["Payment"]);
    expect(document.activeElement).toBe(pick("Payment"));

    key(document.activeElement!, "Escape");
    expect(openScreens()).toEqual([]);
    expect(document.activeElement).toBe(pick("Payment"));
  });

  it("leaves the screens at either end, and no letter does anything", async () => {
    backend();
    render(viewer());
    await screen.findByRole("button", { name: "Bag" });
    pick("Card declined").focus();
    key(pick("Card declined"), "Tab");
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Zoom" }),
    );
    const before = zoom();
    for (const letter of ["p", "c", "f"]) key(pick("Bag"), letter);
    expect(zoom()).toBe(before);
    expect(openScreens()).toEqual([]);
  });

  it("says what a screen is besides its name", async () => {
    backend();
    render(viewer());
    await screen.findByRole("button", { name: "Card declined" });
    const about = pick("Card declined").getAttribute("aria-describedby")!;
    expect(document.getElementById(about)!.textContent).toBe(
      "State of Payment",
    );
  });
});

describe("a Design opened again", () => {
  beforeEach(() => {
    room();
    localStorage.clear();
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  const kept = () =>
    JSON.parse(localStorage.getItem("ticketd:artifact-places") ?? "[]")[0]?.[1];
  const moved = () =>
    document.querySelector<HTMLElement>(".react-flow__viewport")!.style
      .transform;
  const again = (place: object) => {
    cleanup();
    localStorage.setItem(
      "ticketd:artifact-places",
      JSON.stringify([["a", place]]),
    );
  };

  it("stands at the screen and point it was left at", async () => {
    backend();
    const { unmount } = render(viewer());
    await screen.findByRole("button", { name: "Bag" });
    fireEvent.click(pick("Payment"));
    fireEvent.wheel(canvas(), { deltaX: 30, deltaY: 20 });
    await waitFor(() =>
      expect(kept()).toMatchObject({
        version: "v",
        latest: true,
        screen: "Payment",
        view: expect.any(Object),
      }),
    );
    const left = moved();
    const place = kept();
    unmount();

    again(place);
    render(<Opened />);
    await screen.findByRole("button", { name: "Bag" });
    await waitFor(() => expect(openScreens()).toEqual(["Payment"]));
    // The same view, apart from what rounding the middle costs.
    const numbers = (text: string) => text.match(/-?[\d.]+/g)!.map(Number);
    numbers(left).forEach((value, at) =>
      expect(numbers(moved())[at]).toBeCloseTo(value, 3),
    );
  });

  // Fitted anew where it comes back, which may be a narrower Chat tab.
  it("keeps only the screen while nothing has moved it", async () => {
    backend();
    render(viewer());
    await screen.findByRole("button", { name: "Bag" });
    fireEvent.click(pick("Payment"));
    await waitFor(() => expect(kept()).toMatchObject({ screen: "Payment" }));
    expect(kept().view).toBeUndefined();
  });

  it("opens all screens when the screen is gone", async () => {
    backend();
    again({ version: "v", latest: true, screen: "Gone" });
    render(<Opened />);
    await screen.findByRole("button", { name: "Bag" });
    expect(openScreens()).toEqual([]);
  });

  it("opens a screen a link names before the last place", async () => {
    backend();
    again({ version: "v", latest: true, screen: "Payment" });
    render(<Opened screenId="Bag" />);
    await screen.findByRole("button", { name: "Bag" });
    await waitFor(() => expect(openScreens()).toEqual(["Bag"]));
  });
});

/** As the Artifact's viewer opens it: the last place read once. */
function Opened({ screenId }: { screenId?: string }) {
  return (
    <TestReads>
      <DesignViewer
        artifactId="a"
        versionId="v"
        screen={screenId}
        resume={lastDesignPlace("a")}
      />
    </TestReads>
  );
}

describe("a Design with one page and no list", () => {
  beforeEach(() => {
    room();
    localStorage.clear();
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  const asked: string[] = [];
  const listless = (served: string[]) =>
    mockIPC((command) => {
      asked.push(command);
      if (command === "artifact_design") return { status: "none" };
      if (command === "open_artifact_preview")
        return { ...session, pages: served };
      return null;
    });
  const alone = () => (
    <TestReads>
      <DesignViewer
        artifactId="a"
        versionId="v"
        solo="Gift card"
        fallback={<p>Plain</p>}
      />
    </TestReads>
  );

  it("opens as one screen with the same tools", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    listless(["index.html"]);
    render(alone());
    // The page has not said its height yet, so the first one is taken.
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    await screen.findByRole("button", { name: "Gift card" });
    expect(openScreens()).toEqual(["page"]);
    screen.getByRole("button", { name: "Screens: Gift card" });
    screen.getByRole("button", { name: "Play" });
    // Its words are changed by hand, so its draft is read.
    expect(asked).toContain("design_hand");
    vi.useRealTimers();
  });

  it("measures each version anew and keeps the canvas up meanwhile", async () => {
    const versions: Record<string, [string, string]> = {
      v: ["b".repeat(64), "index.html"],
      v2: ["c".repeat(64), "home.html"],
    };
    mockIPC((command, input) => {
      if (command === "artifact_design") return { status: "none" };
      if (command === "open_artifact_preview") {
        const [token, page] =
          versions[(input as { versionId: string }).versionId]!;
        const url = `${session.origin}/p/${token}/index.html`;
        return { ...session, url, token, pages: [page] };
      }
      return null;
    });
    const version = (versionId: string) => (
      <TestReads>
        <DesignViewer artifactId="a" versionId={versionId} solo="Gift card" />
      </TestReads>
    );
    /** The page measured unseen says how long it is. */
    const says = async (file: string, height: number) => {
      const probe = await waitFor(() => {
        const found = document.querySelector<HTMLIFrameElement>(
          `.design-solo-probe[src*="${file}"]`,
        );
        expect(found).not.toBeNull();
        return found!;
      });
      act(() => {
        window.dispatchEvent(
          new MessageEvent("message", {
            source: probe.contentWindow,
            origin: session.origin,
            data: {
              type: "metrics",
              nonce: session.nonce,
              width: 900,
              height,
              viewportWidth: 900,
              clientWidth: 900,
            },
          }),
        );
      });
    };
    const tall = () =>
      document.querySelector<HTMLElement>(".react-flow__node")!.style.height;
    const { rerender } = render(version("v"));
    await says("index.html", 900);
    await waitFor(() => expect(tall()).toBe("900px"));
    const board = canvas();

    rerender(version("v2"));
    expect(canvas()).toBe(board);
    await says("home.html", 1500);
    await waitFor(() => expect(tall()).toBe("1500px"));
    expect(canvas()).toBe(board);
    await waitFor(() =>
      expect(
        document.querySelector('iframe:not(.design-solo-probe)[src*="home"]'),
      ).not.toBeNull(),
    );
  });

  it("stays the ordinary preview with several pages", async () => {
    listless(["index.html", "other.html"]);
    render(alone());
    await screen.findByText("Plain");
    expect(screen.queryByRole("button", { name: "Gift card" })).toBeNull();
  });
});
