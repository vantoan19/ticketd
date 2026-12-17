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
import { MotionProvider } from "@/components/ui/motion";
import { TooltipProvider } from "@/components/ui/tooltip";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { planFlowFixture } from "@/test/plan-work-fixture";
import { PlanFlow } from "./PlanFlow";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const writeText = vi.fn(async () => undefined);
beforeEach(() => {
  Object.assign(navigator, { clipboard: { writeText } });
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
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  writeText.mockClear();
});

test("right-clicking a Flow card offers Open and the Copy rows, keeping the card's Tooltip and ref", async () => {
  const onOpen = vi.fn();
  render(
    <TestReads>
      <MotionProvider>
        <TooltipProvider>
          <PlanFlow id="p1" revision={0} onOpen={onOpen} />
        </TooltipProvider>
      </MotionProvider>
    </TestReads>,
  );
  const card = await screen.findByRole("button", { name: /T-A1/ });
  fireEvent.contextMenu(card);

  const menu = screen.getByRole("menu", { name: "T-A1 actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Open↵", "Copy reference", "Copy Markdown link"]);
  expect(card.getAttribute("data-ctx-target")).toBe("card");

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
          <PlanFlow id="p1" revision={0} onOpen={vi.fn()} />
        </TooltipProvider>
      </MotionProvider>
    </TestReads>,
  );

  await screen.findByRole("button", { name: /T-A1/ });
  mode = "fail";
  act(() => signal.change());
  await screen.findByText(/Couldn't load this Plan’s Flow/);
  expect(screen.getByRole("button", { name: /T-A1/ })).toBeTruthy();

  mode = "recover";
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByRole("button", { name: /T-A2/ });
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
            <PlanFlow id="p1" revision={0} onOpen={vi.fn()} />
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
