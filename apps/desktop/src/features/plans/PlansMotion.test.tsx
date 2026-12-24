// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { MotionProvider } from "@/components/ui/motion";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TooltipProvider } from "@/components/ui/tooltip";
import { TestReads } from "@/lib/workspace-reads/testing";
import { applyTokens, rootTokens } from "@/test/motion-tokens";
import { PlanList } from "./PlanList";

// Opening Plans (DESIGN.md section 12): the header, then each row fades up from
// a soft blur in turn (CSS, enter.css, so these tests check the markers it
// plays from). Timing comes from the tokens, so these tests apply the real ones.

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

let restoreTokens: () => void;
beforeEach(() => {
  restoreTokens = applyTokens(rootTokens);
  bridge.invoke.mockResolvedValue(null);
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
