// @vitest-environment jsdom
import { act, cleanup, screen } from "@testing-library/react";
import { renderWithReads as render } from "@/test/render-with-reads";
import { afterEach, expect, test, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ChatFeatureContext } from "@/features/chats/use-chats";
import type { Plan } from "@/lib/api/plans";
import { PlanHeader } from "./PlanHeader";
import { usePlanHeaderState } from "./usePlanHeaderState";

vi.mock("./AddTicketsDialog", () => ({ AddTicketsDialog: () => null }));
vi.mock("./PlanDocuments", () => ({ PlanDocumentPicker: () => null }));

const samplePlan: Plan = {
  id: "checkout",
  name: "Safer checkout",
  purpose: "Keep one charge and one receipt.",
  archived: false,
};

function Harness() {
  const edit = usePlanHeaderState(samplePlan.id);
  const state = {
    view: {
      plan: samplePlan,
      counts: {
        todo: 2,
        in_progress: 1,
        in_review: 0,
        done: 0,
        canceled: 0,
        duplicate: 0,
      },
      documents: [],
    },
    loadError: null,
    reload: () => {},
    pending: false,
    adding: false,
    setAdding: () => {},
    apply: async () => true,
  };
  return (
    <TooltipProvider>
      <ChatFeatureContext.Provider
        value={{ requestChat: vi.fn(), pendingRequest: null } as never}
      >
        <PlanHeader
          plan={samplePlan}
          plans={[samplePlan]}
          state={state as never}
          mode="board"
          onModeChange={() => {}}
          onShowTicketView={() => {}}
          edit={edit}
          narrow
          detailsOpen={false}
          detailsDocked={false}
          onToggleDetails={() => {}}
          tabsOpen={false}
          onToggleTabs={() => {}}
        />
      </ChatFeatureContext.Provider>
    </TooltipProvider>
  );
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

test("condenses Plan view switch to a dropdown on a narrow main-object header, keeping one row", () => {
  const callbacks: ResizeObserverCallback[] = [];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: ResizeObserverCallback) {
        callbacks.push(callback);
      }
      observe() {}
      disconnect() {}
      unobserve() {}
    },
  );
  const { container } = render(<Harness />);
  const header = container.querySelector("header.ui-pane-header");
  expect(header?.classList.contains("ui-pane-header-responsive")).toBe(true);
  expect(screen.getByRole("radiogroup", { name: "Plan view" })).toBeTruthy();

  act(() => {
    for (const callback of callbacks) {
      callback(
        [{ contentRect: { width: 390 } } as ResizeObserverEntry],
        {} as ResizeObserver,
      );
    }
  });
  expect(screen.queryByRole("radiogroup", { name: "Plan view" })).toBeNull();
  expect(screen.getByRole("button", { name: "Board" })).toBeTruthy();
  expect(header?.classList.contains("ui-pane-header-responsive")).toBe(false);

  act(() => {
    for (const callback of callbacks) {
      callback(
        [{ contentRect: { width: 900 } } as ResizeObserverEntry],
        {} as ResizeObserver,
      );
    }
  });
  expect(screen.getByRole("radiogroup", { name: "Plan view" })).toBeTruthy();
});
