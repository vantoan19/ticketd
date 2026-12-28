// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import userEvent from "@testing-library/user-event";
import { MotionProvider } from "@/components/ui/motion";
import { TooltipProvider } from "@/components/ui/tooltip";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { planFlowFixture } from "@/test/plan-work-fixture";
import { PlanFlow } from "./PlanFlow";
import type { FlowPlace } from "@/features/tickets/tickets-place";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const writeText = vi.fn(async () => undefined);
beforeEach(() => {
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "plan_flow"
      ? planFlowFixture(
          [
            {
              reference: "T-A1",
              title: "T-A1 title",
              status: "Todo",
              availability: "Ready",
              prerequisites: [],
            },
          ],
          [["T-A1"], [], []],
          [],
        )
      : null,
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  writeText.mockClear();
});

test("right-clicking a Flow card offers Open and the Copy rows, keeping the card's ref", async () => {
  const onOpen = vi.fn();
  render(
    <TestReads>
      <MotionProvider>
        <TooltipProvider>
          <PlanFlow id="p1" onOpen={onOpen} />
        </TooltipProvider>
      </MotionProvider>
    </TestReads>,
  );
  const card = await screen.findByRole("button", { name: /^T-A1 / });
  fireEvent.contextMenu(card);

  const menu = screen.getByRole("menu", { name: "T-A1 actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Open↵", "Copy reference", "Copy Markdown link"]);

  fireEvent.click(
    within(menu).getByRole("menuitem", { name: "Copy Markdown link" }),
  );
  await waitFor(() =>
    expect(writeText).toHaveBeenCalledWith("[T-A1](ticketd://ticket/T-A1)"),
  );
  fireEvent.contextMenu(card);
  fireEvent.click(screen.getByRole("menuitem", { name: /^Open/ }));
  expect(onOpen).toHaveBeenCalledWith("T-A1");
});

function traceableFlow(
  readPlace?: () => FlowPlace | undefined,
  onPlaceChange?: (place: FlowPlace) => void,
) {
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "plan_flow"
      ? planFlowFixture(
          [
            { reference: "T-A1", title: "Review payments", status: "Todo" },
            { reference: "T-A2", title: "Unrelated receipt", status: "Todo" },
            { reference: "T-A3", title: "Fix checkout", status: "Todo" },
            { reference: "T-A4", title: "Ship release", status: "Todo" },
          ],
          [["T-A1", "T-A2"], ["T-A3"], ["T-A4"]],
          [
            { blocker: "T-A1", dependent: "T-A3" },
            { blocker: "T-A3", dependent: "T-A4" },
          ],
        )
      : null,
  );
  const onOpen = vi.fn();
  const result = render(
    <TestReads>
      <MotionProvider>
        <TooltipProvider>
          <PlanFlow
            id="p1"
            onOpen={onOpen}
            {...(readPlace && { readPlace })}
            {...(onPlaceChange && { onPlaceChange })}
          />
        </TooltipProvider>
      </MotionProvider>
    </TestReads>,
  );
  return { ...result, onOpen };
}

test("follows a dependency and returns to the focused branch when Flow is reopened", async () => {
  const user = userEvent.setup();
  let place: FlowPlace | undefined;
  const first = traceableFlow(
    () => place,
    (next) => {
      place = next;
    },
  );
  const payment = await screen.findByRole("button", {
    name: /^T-A1 .*Review payments/,
  });
  const checkout = screen.getByRole("button", { name: /^T-A3 .*Fix checkout/ });
  const reveal = vi.fn();
  Object.defineProperty(checkout, "scrollIntoView", { value: reveal });
  await user.click(payment);
  await user.keyboard("{ArrowRight}");
  expect(document.activeElement).toBe(checkout);
  expect(reveal).toHaveBeenCalledWith({ block: "nearest", inline: "nearest" });
  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Locate T-A3" }),
  );
  await user.tab({ shift: true });
  expect(document.activeElement).toBe(checkout);
  await user.click(screen.getByRole("button", { name: "Focus branch" }));
  expect(
    screen.queryByRole("button", { name: /^T-A2 .*Unrelated receipt/ }),
  ).toBeNull();
  expect(
    screen.getByRole("button", { name: /^T-A4 .*Ship release/ }),
  ).toBeTruthy();
  await user.keyboard("{Enter}");
  expect(first.onOpen).toHaveBeenCalledWith("T-A3");
  first.unmount();

  traceableFlow(() => place);
  expect(
    (
      await screen.findByRole("button", { name: /^T-A3 .*Fix checkout/ })
    ).getAttribute("aria-pressed"),
  ).toBe("true");
  expect(
    screen.queryByRole("button", { name: /^T-A2 .*Unrelated receipt/ }),
  ).toBeNull();
  await user.click(screen.getByRole("button", { name: "Show all" }));
  expect(
    await screen.findByRole("button", { name: /^T-A2 .*Unrelated receipt/ }),
  ).toBeTruthy();
});

test("updates a focused Flow branch after links change and lets you leave an unavailable branch", async () => {
  const signal = fakeChangeSignal();
  const origin = {
    reference: "T-A1",
    title: "Origin",
    status: "Todo",
  } as const;
  const former = {
    reference: "T-A2",
    title: "Former link",
    status: "Todo",
  } as const;
  const later = {
    reference: "T-A3",
    title: "New link",
    status: "Todo",
  } as const;
  let snapshot = planFlowFixture(
    [origin, former, later],
    [["T-A1", "T-A3"], ["T-A2"], []],
    [{ blocker: "T-A1", dependent: "T-A2" }],
  );
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "plan_flow" ? snapshot : null,
  );
  render(
    <TestReads signal={signal}>
      <MotionProvider>
        <TooltipProvider>
          <PlanFlow id="p1" onOpen={vi.fn()} />
        </TooltipProvider>
      </MotionProvider>
    </TestReads>,
  );
  const card = (reference: string) => ({ name: new RegExp(`^${reference} `) });
  fireEvent.click(await screen.findByRole("button", card("T-A1")));
  fireEvent.click(screen.getByRole("button", { name: "Focus branch" }));
  expect(screen.getByRole("button", card("T-A2"))).toBeTruthy();
  expect(screen.queryByRole("button", card("T-A3"))).toBeNull();

  snapshot = planFlowFixture(
    [origin, former, later],
    [["T-A1", "T-A2"], ["T-A3"], []],
    [{ blocker: "T-A1", dependent: "T-A3" }],
  );
  act(() => signal.change());
  expect(await screen.findByRole("button", card("T-A3"))).toBeTruthy();
  expect(screen.queryByRole("button", card("T-A2"))).toBeNull();

  snapshot = planFlowFixture([former, later], [["T-A2", "T-A3"], [], []], []);
  act(() => signal.change());
  expect(
    await screen.findByText("The branch origin is no longer in Flow."),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Show all" }));
  expect(await screen.findByRole("button", card("T-A2"))).toBeTruthy();
  expect(screen.getByRole("button", card("T-A3"))).toBeTruthy();
});

test("locates a Flow ticket by title or reference before opening it with Enter", async () => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
    configurable: true,
    value: vi.fn(),
  });
  const user = userEvent.setup();
  const { onOpen } = traceableFlow();
  const payment = await screen.findByRole("button", {
    name: /^T-A1 .*Review payments/,
  });
  await user.click(payment);
  await user.keyboard("{End}");
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: /^T-A2 .*Unrelated receipt/ }),
  );
  await user.keyboard("/");
  const search = await screen.findByRole("combobox", { name: "Find in Flow" });
  await user.type(search, "checkout");
  expect(
    screen.getByRole("option", { name: /T-A3.*Fix checkout/ }),
  ).toBeTruthy();
  await user.keyboard("{Enter}");
  const checkout = screen.getByRole("button", { name: /^T-A3 .*Fix checkout/ });
  expect(document.activeElement).toBe(checkout);
  expect(onOpen).not.toHaveBeenCalled();
  await user.keyboard("{Enter}");
  expect(onOpen).toHaveBeenCalledWith("T-A3");
  await user.keyboard("/");
  await user.type(
    await screen.findByRole("combobox", { name: "Find in Flow" }),
    "T-A1",
  );
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(payment);
  await user.click(screen.getByRole("button", { name: "Locate T-A1" }));
  expect(document.activeElement).toBe(payment);
});

test("keeps Flow cards on screen with Retry when a background refresh fails", async () => {
  const signal = fakeChangeSignal();
  const base = bridge.invoke.getMockImplementation()!;
  let mode: "first" | "fail" | "recover" = "first";
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command !== "plan_flow") return base(command);
    if (mode === "fail") throw new Error("workspace busy");
    if (mode === "recover") {
      return planFlowFixture(
        [
          {
            reference: "T-A2",
            title: "Recovered ticket",
            status: "Todo",
            availability: "Ready",
            prerequisites: [],
          },
        ],
        [["T-A2"], [], []],
        [],
      );
    }
    return base(command);
  });

  render(
    <TestReads signal={signal}>
      <MotionProvider>
        <TooltipProvider>
          <PlanFlow id="p1" onOpen={vi.fn()} />
        </TooltipProvider>
      </MotionProvider>
    </TestReads>,
  );

  await screen.findByRole("button", { name: /^T-A1 / });
  mode = "fail";
  act(() => signal.change());
  await screen.findByText(/Couldn't load this Plan’s Flow/);
  expect(screen.getByRole("button", { name: /^T-A1 / })).toBeTruthy();

  mode = "recover";
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByRole("button", { name: /^T-A2 / });
  expect(screen.queryByText(/Couldn't load this Plan’s Flow/)).toBeNull();
});

test("PlanFlow waits 300 ms before showing Loading Flow and its placeholder skeletons", () => {
  vi.useFakeTimers();
  try {
    bridge.invoke.mockImplementation(() => new Promise(() => {}));
    render(
      <TestReads>
        <MotionProvider>
          <TooltipProvider>
            <PlanFlow id="p1" onOpen={vi.fn()} />
          </TooltipProvider>
        </MotionProvider>
      </TestReads>,
    );
    act(() => void vi.advanceTimersByTime(299));
    expect(screen.queryByText("Loading Flow…")).toBeNull();
    expect(document.querySelector('[data-slot="skeleton"]')).toBeNull();

    act(() => void vi.advanceTimersByTime(1));
    expect(screen.getByText("Loading Flow…")).toBeTruthy();
    const skeletons = [...document.querySelectorAll('[data-slot="skeleton"]')];
    expect(skeletons.length).toBeGreaterThan(0);
    expect(skeletons.every((el) => el.hasAttribute("data-immediate"))).toBe(
      true,
    );
  } finally {
    vi.useRealTimers();
  }
});

test("j moves through every Flow card and the lines of the selected one are lit", async () => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
    configurable: true,
    value: vi.fn(),
  });
  const user = userEvent.setup();
  traceableFlow();
  const card = (reference: string) =>
    screen.getByRole("button", { name: new RegExp(`^${reference} `) });
  const lit = () =>
    [...document.querySelectorAll("[data-edge][data-lit]")].map((line) =>
      line.getAttribute("data-edge"),
    );
  await user.click(
    await screen.findByRole("button", { name: /^T-A1 .*Review payments/ }),
  );
  expect(lit()).toEqual(["T-A1:T-A3"]);
  await user.keyboard("j");
  expect(document.activeElement).toBe(card("T-A3"));
  expect(lit()).toEqual(["T-A1:T-A3", "T-A3:T-A4"]);
  await user.keyboard("{ArrowRight}");
  expect(lit()).toEqual(["T-A3:T-A4"]);
});

test("the bar below lists three or more blockers and opens one outside the Plan", async () => {
  const blocker = (reference: string) => ({
    reference,
    title: `${reference} title`,
    status: "Todo",
    trashed: false,
    unresolved: true,
  });
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "plan_flow"
      ? planFlowFixture(
          [
            { reference: "T-A1", title: "First", status: "Todo" },
            { reference: "T-A2", title: "Second", status: "Todo" },
            {
              reference: "T-A3",
              title: "Waits",
              status: "Todo",
              prerequisites: ["T-A1", "T-A2", "T-X9"].map(blocker),
            },
          ],
          [["T-A1", "T-A2"], ["T-A3"], []],
          [
            { blocker: "T-A1", dependent: "T-A3" },
            { blocker: "T-A2", dependent: "T-A3" },
          ],
        )
      : null,
  );
  const onOpen = vi.fn();
  const user = userEvent.setup();
  render(
    <TestReads>
      <MotionProvider>
        <TooltipProvider>
          <PlanFlow id="p1" onOpen={onOpen} />
        </TooltipProvider>
      </MotionProvider>
    </TestReads>,
  );
  await user.click(await screen.findByRole("button", { name: /^T-A3 / }));
  await user.click(screen.getByRole("button", { name: "3 tickets" }));
  await user.click(screen.getByRole("button", { name: /T-X9.*outside Plan/ }));
  expect(onOpen).toHaveBeenCalledWith("T-X9", { title: "T-X9 title" });
});
