// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { RecordTabStage } from "@/features/tabs/RecordTabStage";
import type { Project, Ticket } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { planWorkFixture } from "@/test/plan-work-fixture";
import { TickingChanges } from "@/test/ticking-changes";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const project: Project = {
  id: "proj-1",
  name: "ticketd",
  path: "/work/ticketd",
  paths: ["/work/ticketd"],
  archived: false,
};

const plan: Plan = {
  id: "plan-1",
  name: "Account switching",
  purpose: "Isolate cached lists across sign-ins",
  archived: false,
};

const ticket: Ticket = {
  id: "ticket-1",
  reference: "T-UB412",
  title: "Clear the ticket list when accounts change",
  body: "Cached items should clear on sign-out.",
  status: "In progress",
  tags: ["ui"],
  project_id: project.id,
  plan_id: plan.id,
  trashed: false,
  updated_at: "2026-12-18T10:00:00Z",
  latest_update: null,
  availability: null,
  prerequisites: [],
  duplicate_of: null,
  duplicates: [],
  duplicate_redirect: null,
  source: null,
  publication: null,
  parent: null,
  children: [],
};

const doneTicket: Ticket = {
  ...ticket,
  id: "ticket-2",
  reference: "T-UB413",
  title: "Reset saved filters",
  status: "Done",
};

beforeEach(() => {
  Element.prototype.scrollIntoView = () => {};
  window.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      switch (command) {
        case "show_ticket":
          return args?.reference === doneTicket.reference ? doneTicket : ticket;
        case "ticket_attachments":
        case "ticket_documents":
        case "ticket_activity":
        case "list_progress":
        case "ticket_runs":
          return [];
        case "ticket_evidence":
          return { total: 0, items: [] };
        case "show_plan":
          return {
            plan: { ...plan, spec_document_id: null },
            members: [ticket, doneTicket].map((t) => ({
              id: t.id,
              reference: t.reference,
              title: t.title,
              status: t.status,
              project_id: t.project_id,
              availability: "Ready",
              parent: null,
              children: [],
              prerequisites: [],
              updated_at: t.updated_at,
              latest_update: null,
            })),
            documents: [],
            counts: {
              todo: 0,
              in_progress: 1,
              in_review: 0,
              done: 1,
              canceled: 0,
              duplicate: 0,
            },
            latest_updates: {},
            status_since: {},
            work: planWorkFixture([ticket, doneTicket]),
            work_summary: null,
            pull_request: null,
          };
        default:
          return bridgeDefault(command, args);
      }
    },
  );
});

afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
});

describe("RecordTabStage reader bars and narrow layout", () => {
  test("ticket reader bar uses icon-compact controls and mono reference", async () => {
    render(
      <TooltipProvider>
        <TickingChanges>
          <TestReads>
            <RecordTabStage
              recordKind="ticket"
              id={ticket.reference}
              reference={ticket.reference}
              title={ticket.title}
              active
              projects={[project]}
              plans={[plan]}
              onKeepPreview={vi.fn()}
              onPromoteRecord={vi.fn()}
            />
          </TestReads>
        </TickingChanges>
      </TooltipProvider>,
    );

    const bar = document.querySelector<HTMLElement>(
      '[data-reader-bar="ticket"]',
    )!;
    expect(bar).toBeTruthy();
    expect(bar.querySelector(".reader-bar-ref")?.textContent).toBe("T-UB412");

    const copyBtn = within(bar).getByRole("button", { name: "Copy reference" });
    expect(copyBtn.getAttribute("data-size")).toBe("icon-compact");

    const moreBtn = within(bar).getByRole("button", {
      name: "Actions for T-UB412",
    });
    expect(moreBtn.getAttribute("data-size")).toBe("icon-compact");

    const openBtn = within(bar).getByRole("button", {
      name: "Open T-UB412 as main view",
    });
    expect(openBtn.getAttribute("data-size")).toBe("compact");

    await screen.findByText("Clear the ticket list when accounts change");
  });

  test("the ticket's Plan is a link that opens the Plan as a tab", async () => {
    const onOpenRecordTab = vi.fn();
    render(
      <TooltipProvider>
        <TickingChanges>
          <TestReads>
            <RecordTabStage
              recordKind="ticket"
              id={ticket.reference}
              reference={ticket.reference}
              title={ticket.title}
              active
              projects={[project]}
              plans={[plan]}
              onKeepPreview={vi.fn()}
              onPromoteRecord={vi.fn()}
              onOpenRecordTab={onOpenRecordTab}
            />
          </TestReads>
        </TickingChanges>
      </TooltipProvider>,
    );
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Open Plan Account switching",
      }),
    );
    expect(onOpenRecordTab).toHaveBeenCalledWith(
      expect.objectContaining({ recordKind: "plan", id: plan.id }),
      undefined,
    );
  });

  test("plan reader bar shows static Plan label, 15px Layers icon, icon-compact actions, and narrow done summary", async () => {
    render(
      <TooltipProvider>
        <TickingChanges>
          <TestReads>
            <RecordTabStage
              recordKind="plan"
              id={plan.id}
              title={plan.name}
              active
              projects={[project]}
              plans={[plan]}
              onKeepPreview={vi.fn()}
              onPromoteRecord={vi.fn()}
            />
          </TestReads>
        </TickingChanges>
      </TooltipProvider>,
    );

    const bar = document.querySelector<HTMLElement>(
      '[data-reader-bar="plan"]',
    )!;
    expect(bar).toBeTruthy();
    expect(bar.querySelector(".reader-bar-title")?.textContent).toBe("Plan");
    expect(bar.textContent).not.toContain("Account switching");

    const icon = bar.querySelector<SVGSVGElement>(".reader-bar-icon");
    expect(icon?.getAttribute("width")).toBe("15");
    expect(icon?.getAttribute("height")).toBe("15");

    const moreBtn = within(bar).getByRole("button", {
      name: "Actions for Account switching",
    });
    expect(moreBtn.getAttribute("data-size")).toBe("icon-compact");

    // Each pane carries the switch; the Plan pane's is the one on show.
    const summary = await screen.findAllByText("1 of 2 done", {
      selector: ".plan-overview-switch-summary",
    });
    expect(summary.length).toBeGreaterThan(0);
    expect(
      screen.getByRole("heading", { name: "Account switching", level: 1 }),
    ).toBeTruthy();
  });
});
