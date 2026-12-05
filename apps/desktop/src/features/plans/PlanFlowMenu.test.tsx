// @vitest-environment jsdom
import {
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
    <MotionProvider>
      <TooltipProvider>
        <PlanFlow id="p1" revision={0} onOpen={onOpen} />
      </TooltipProvider>
    </MotionProvider>,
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
