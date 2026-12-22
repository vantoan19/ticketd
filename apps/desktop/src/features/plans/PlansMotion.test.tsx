// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { MotionProvider } from "@/components/ui/motion";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TooltipProvider } from "@/components/ui/tooltip";
import { TestReads } from "@/lib/workspace-reads/testing";
import { planFlowFixture } from "@/test/plan-work-fixture";
import { applyTokens, rootTokens } from "@/test/motion-tokens";
import { PlanFlow } from "./PlanFlow";
import { PlanList } from "./PlanList";

// Opening Plans and a Plan's Flow (DESIGN.md section 12): the header, then each
// row fades up from a soft blur in turn (CSS, enter.css, so these tests check
// the markers it plays from); the Flow's lanes arrive left to right and its
// lines draw once both ends are in place. Timing comes from the tokens, so
// these tests apply the real ones.

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const prerequisite = (reference: string) => ({
  reference,
  title: reference,
  status: "Todo",
  trashed: false,
  unresolved: true,
});
const ticket = (reference: string, blockers: string[] = []) => ({
  reference,
  title: `${reference} title`,
  status: "Todo",
  availability: blockers.length ? "Blocked" : "Ready",
  prerequisites: blockers.map(prerequisite),
});
let restoreTokens: () => void;
beforeEach(() => {
  restoreTokens = applyTokens(rootTokens);
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "plan_flow"
      ? planFlowFixture(
          [ticket("T-A1"), ticket("T-B1", ["T-A1"]), ticket("T-C1", ["T-B1"])],
          [["T-A1"], ["T-B1"], ["T-C1"]],
          [
            { blocker: "T-A1", dependent: "T-B1" },
            { blocker: "T-B1", dependent: "T-C1" },
          ],
        )
      : null,
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  restoreTokens();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const plans = [
  { id: "p1", name: "Launch", archived: false, purpose: "" },
  { id: "p2", name: "Docs", archived: false, purpose: "" },
];
function list() {
  return render(
    <MotionProvider>
      <TooltipProvider>
        <TestReads>
          <StatusLineRegion>
            <PlanList
              plans={plans}
              archived={false}
              onOpen={() => {}}
              onArchivedChange={() => {}}
              refresh={async () => {}}
            />
          </StatusLineRegion>
        </TestReads>
      </TooltipProvider>
    </MotionProvider>,
  );
}
const appears = (root: HTMLElement) => [
  ...root.querySelectorAll<HTMLElement>('[data-slot="appear"]'),
];

const steps = (root: HTMLElement) => [
  ...root.querySelectorAll<HTMLElement>("[data-enter]"),
];

test("Plans arrange their own entrance: the header, then each row, a stagger step apart", async () => {
  const { container } = list();
  await screen.findByRole("list", { name: "Active Plans" });
  expect(
    container
      .querySelector('[data-slot="management-page"]')
      ?.hasAttribute("data-own-entrance"),
  ).toBe(true);
  const [header, ...rows] = steps(container);
  expect(header?.querySelector('[data-slot="page-header"]')).not.toBeNull();
  expect(rows.map((row) => row.textContent)).toEqual([
    expect.stringContaining("Launch"),
    expect.stringContaining("Docs"),
  ]);
  expect(
    steps(container).map((each) => each.style.getPropertyValue("--enter-step")),
  ).toEqual(["0", "1", "2"]);
});

test("the Flow's edge-draw timing is named, not a bare multiplier", () => {
  const css = readFileSync(join(__dirname, "plan-flow.css"), "utf8");
  expect(css).toContain("--edge-wait-entrances: 2;");
  expect(css).toContain("--edge-draw-entrances: 1.75;");
  expect(css).not.toMatch(/calc\(var\(--dur-enter\) \* [\d.]+\)/);
});

function flow() {
  return render(<PlanFlow id="p1" onOpen={() => {}} />, {
    wrapper: ({ children }) => (
      <TestReads>
        <MotionProvider>
          <TooltipProvider>{children}</TooltipProvider>
        </MotionProvider>
      </TestReads>
    ),
  });
}
/** Cards one lane apart, so a line runs from each blocker to its dependent. */
function placeLanes() {
  return vi
    .spyOn(Element.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: Element) {
      const reference = this.getAttribute("aria-label")?.split(" ")[0];
      const lane = reference === "T-B1" ? 1 : reference === "T-C1" ? 2 : 0;
      const x = lane * 344;
      return {
        x,
        y: 0,
        left: x,
        right: x + 296,
        top: 0,
        bottom: 86,
        width: 296,
        height: 86,
        toJSON: () => ({}),
      };
    });
}

test("a Flow's lane headings and tickets arrive in turn, left to right", async () => {
  const { container } = flow();
  await screen.findByRole("button", { name: /T-A1/ });
  const arrivals = appears(container).map((each) => each.textContent);
  expect(arrivals).toEqual([
    expect.stringContaining("Can start"),
    expect.stringContaining("T-A1"),
    expect.stringContaining("After one step"),
    expect.stringContaining("T-B1"),
    expect.stringContaining("Later"),
    expect.stringContaining("T-C1"),
  ]);
});

test("a Flow's dependency lines mount with the cards, ready to draw along their length", async () => {
  vi.stubGlobal("requestAnimationFrame", () => 1);
  placeLanes();
  const { container } = flow();
  await screen.findByRole("button", { name: /T-A1/ });
  const lines = container.querySelectorAll("path[data-edge]");
  expect(lines).toHaveLength(2);
  for (const line of lines) {
    expect(line.getAttribute("data-slot")).toBe("drawn-path");
    expect(line.getAttribute("pathLength")).toBe("1");
  }
});

test("selecting a Flow card with the keyboard highlights its links without measuring cards", async () => {
  const readRect = placeLanes();
  const { container } = flow();
  const first = await screen.findByRole("button", { name: /T-A1/ });
  const second = screen.getByRole("button", { name: /T-B1/ });
  const lines = () => [...container.querySelectorAll("path[data-edge]")];
  await waitFor(() => expect(lines()).toHaveLength(2));
  const paths = lines().map((line) => line.getAttribute("d"));

  fireEvent.click(first);
  expect(lines().map((line) => line.hasAttribute("data-hot"))).toEqual([
    true,
    false,
  ]);
  readRect.mockClear();
  fireEvent.keyDown(second, { key: "ArrowDown" });

  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: /^T-C1 / }),
  );
  expect(lines().map((line) => line.hasAttribute("data-hot"))).toEqual([
    false,
    true,
  ]);
  expect(lines().map((line) => line.getAttribute("d"))).toEqual(paths);
  expect(readRect).not.toHaveBeenCalled();
});

test("a Flow measures each card once when several resizes land in the same frame", async () => {
  bridge.invoke.mockResolvedValue(
    planFlowFixture(
      [
        ticket("T-A1"),
        ticket("T-B1", ["T-A1"]),
        ticket("T-C1", ["T-A1", "T-B1"]),
      ],
      [["T-A1"], ["T-B1"], ["T-C1"]],
      [
        { blocker: "T-A1", dependent: "T-B1" },
        { blocker: "T-B1", dependent: "T-C1" },
        { blocker: "T-A1", dependent: "T-C1" },
      ],
    ),
  );
  let notifyResize = () => {};
  vi.stubGlobal(
    "ResizeObserver",
    class implements ResizeObserver {
      constructor(notify: ResizeObserverCallback) {
        notifyResize = () => notify([], this);
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  let middleHeight = 86;
  const readRect = vi
    .spyOn(Element.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: Element) {
      const reference = this.getAttribute("aria-label")?.split(" ")[0];
      if (reference === "T-A1") return new DOMRect(0, 0, 296, 86);
      if (reference === "T-B1") return new DOMRect(344, 0, 296, middleHeight);
      if (reference === "T-C1") return new DOMRect(688, 0, 296, 100);
      return new DOMRect();
    });
  const { container, rerender } = flow();
  const skipLink = () => container.querySelector('path[data-edge="T-A1:T-C1"]');
  await waitFor(() =>
    expect(skipLink()?.getAttribute("d")).toContain("328 92 L656 92"),
  );

  middleHeight = 120;
  readRect.mockClear();
  act(() => {
    notifyResize();
    notifyResize();
    notifyResize();
  });
  expect(readRect).not.toHaveBeenCalled();

  await act(async () => {
    await new Promise<void>((resolve) =>
      requestAnimationFrame(() => resolve()),
    );
  });
  const cardsRead = readRect.mock.contexts.filter(
    (element) => element instanceof HTMLButtonElement,
  );
  expect(cardsRead).toHaveLength(3);
  expect(new Set(cardsRead).size).toBe(3);
  expect(skipLink()?.getAttribute("d")).toContain("328 126 L656 126");

  middleHeight = 140;
  readRect.mockClear();
  act(() => notifyResize());
  rerender(<PlanFlow id="p1" active={false} onOpen={() => {}} />);
  await act(async () => {
    await new Promise<void>((resolve) =>
      requestAnimationFrame(() => resolve()),
    );
  });
  expect(readRect).not.toHaveBeenCalled();

  rerender(<PlanFlow id="p1" onOpen={() => {}} />);
  await waitFor(() =>
    expect(skipLink()?.getAttribute("d")).toContain("328 146 L656 146"),
  );
});

test("a line is measured again when a card lands, so it ends where the card is", async () => {
  placeLanes();
  const { container } = flow();
  await screen.findByRole("button", { name: /T-A1/ });
  await waitFor(() =>
    expect(container.querySelectorAll("path[data-edge]")).toHaveLength(2),
  );
  const before = container.querySelector("path[data-edge]")!.getAttribute("d");
  // The first lane's card was painted low while it rose; it lands 6px higher.
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(
    function (this: Element) {
      const lane = this.getAttribute("aria-label")?.startsWith("T-B1") ? 1 : 0;
      return {
        x: lane * 344,
        y: 0,
        left: lane * 344,
        right: lane * 344 + 296,
        top: lane ? 0 : -6,
        bottom: 86,
        width: 296,
        height: 86,
        toJSON: () => ({}),
      };
    },
  );
  await waitFor(() =>
    expect(
      container.querySelector("path[data-edge]")!.getAttribute("d"),
    ).not.toBe(before),
  );
});

test("a lane's panel arrives with its heading, on the heading's step, not before it", async () => {
  const { container } = flow();
  await screen.findByRole("button", { name: /T-A1/ });
  const lanes = [
    ...container.querySelectorAll<HTMLElement>(".ui-graph-flow-lane"),
  ];
  // The heading's `Appear` takes the same index, three steps a lane.
  expect(
    lanes.map((lane) => lane.style.getPropertyValue("--enter-step")),
  ).toEqual(["0", "3", "6"]);
  // jsdom cannot paint a panel, so the rule is read as written: the well fades
  // in from transparent over the entrance, held until its step.
  const css = readFileSync(join(__dirname, "plan-flow.css"), "utf8");
  expect(css).toMatch(
    /@keyframes plan-flow-lane-in\s*\{\s*from\s*\{\s*background-color:\s*transparent/,
  );
  expect(css).toMatch(
    /\.plan-flow-lanes > \.ui-graph-flow-lane\s*\{\s*animation:\s*plan-flow-lane-in var\(--dur-enter\) var\(--ease-out\) backwards;\s*animation-delay:\s*calc\(\s*var\(--stagger\) \* min\(var\(--enter-step, 0\), var\(--stagger-steps\)\)\s*\)/,
  );
});
