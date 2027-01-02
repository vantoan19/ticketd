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
import userEvent from "@testing-library/user-event";
import { useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useNavigation } from "@/app/navigation";
import { ChatDetail } from "@/features/chats/ChatDetail";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { PlanDetailsSidebar } from "@/features/plans/PlanDetailsSidebar";
import { PlanHeader } from "@/features/plans/PlanHeader";
import { PlanOverview } from "@/features/plans/PlanOverview";
import { usePlanHeaderState } from "@/features/plans/usePlanHeaderState";
import {
  MainObjectAttachmentOpenerContext,
  MainObjectDetailsPopover,
  MainObjectTabsPanel,
  MainObjectTabsProvider,
  clampTabsPanelWidth,
  useContainerWidth,
  useMainObjectDetailsState,
  useMainObjectPanelState,
  useMainObjectTabStore,
  useMainObjectTabs,
  type MainObjectTabsExtensions,
} from "@/features/tabs";
import { TicketDetails } from "@/features/tickets/TicketDetails";
import type { Project, Ticket } from "@/lib/api/client";
import type { Plan, View } from "@/lib/api/plans";
import type { PlanFeedEntry, PlanRecord } from "@/lib/api/plan-records";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { planWorkFixture } from "@/test/plan-work-fixture";
import { useRecordTabsLayout } from "./use-record-tabs-layout";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const resizeListeners = new Map<Element, ResizeObserverCallback[]>();
window.ResizeObserver = class {
  constructor(private callback: ResizeObserverCallback) {}
  observe(target: Element) {
    const callbacks = resizeListeners.get(target) ?? [];
    callbacks.push(this.callback);
    resizeListeners.set(target, callbacks);
  }
  unobserve() {}
  disconnect() {}
};

Element.prototype.scrollIntoView = () => {};
Element.prototype.hasPointerCapture = () => false;
Element.prototype.releasePointerCapture = () => {};

function setElementWidth(target: Element, width: number) {
  Object.defineProperty(target, "clientWidth", {
    configurable: true,
    value: width,
  });
  Object.defineProperty(target, "getBoundingClientRect", {
    configurable: true,
    value: () =>
      ({
        width,
        height: 820,
        top: 0,
        left: 0,
        right: width,
        bottom: 820,
        x: 0,
        y: 0,
        toJSON() {
          return this;
        },
      }) as DOMRect,
  });
  act(() => {
    for (const callback of resizeListeners.get(target) ?? []) {
      callback(
        [{ target, contentRect: { width } } as ResizeObserverEntry],
        {} as ResizeObserver,
      );
    }
  });
}

const sharedProject: Project = {
  id: "proj-1",
  name: "ticketd",
  path: "/work/ticketd",
  paths: ["/work/ticketd"],
  archived: false,
};

const samplePlan: Plan = {
  id: "plan-1",
  name: "Tabs rollout",
  purpose: "Bring Details and Tabs to every main object",
  archived: false,
};

const ticketAlpha: Ticket = {
  id: "ticket-1",
  reference: "T-UB412",
  title: "Add Ticket tabs",
  body: "See attached design notes.",
  status: "In progress",
  tags: ["ui"],
  project_id: sharedProject.id,
  plan_id: samplePlan.id,
  trashed: false,
  availability: null,
  parent: null,
  children: [],
  prerequisites: [],
};

const ticketBeta: Ticket = {
  ...ticketAlpha,
  id: "ticket-2",
  reference: "T-UB413",
  title: "Second ticket in same folder",
  body: "Another ticket sharing /work/ticketd.",
};

const ticketAttachmentOne = {
  id: "att-ticket-1",
  display_name: "ticket-spec.md",
  original_filename: "ticket-spec.md",
  size_bytes: 256,
  kind: "local_snapshot" as const,
  locator: "att-ticket-1/ticket-spec.md",
};

const ticketAttachmentTwo = {
  id: "att-ticket-2",
  display_name: "ticket-trace.log",
  original_filename: "ticket-trace.log",
  size_bytes: 128,
  kind: "local_snapshot" as const,
  locator: "att-ticket-2/ticket-trace.log",
};

const planAttachmentOne = {
  id: "att-plan-1",
  display_name: "plan-roadmap.md",
  original_filename: "plan-roadmap.md",
  size_bytes: 400,
  kind: "local_snapshot" as const,
  locator: "att-plan-1/plan-roadmap.md",
};

const planViewData: View = {
  plan: { ...samplePlan, spec_document_id: "doc-spec" },
  counts: {
    todo: 2,
    in_progress: 1,
    in_review: 1,
    done: 3,
    duplicate: 0,
    canceled: 0,
  },
  members: [
    { ...ticketAlpha, updated_at: "2026-12-18T12:00:00Z" },
  ] as unknown as View["members"],
  latest_updates: {},
  status_since: {},
  pull_request: null,
  work: planWorkFixture([ticketAlpha]),
  work_summary: null,
  documents: [
    {
      id: "doc-spec",
      heading: "Tabs Main Objects Spec",
      trashed: false,
    },
  ],
};

const planRecordData: PlanRecord = {
  plan_id: samplePlan.id,
  latest_update: null,
  update_count: 1,
  event_count: 0,
  seen_through: null,
  unread: false,
  evidence: { total: 0, items: [], proof: [], pull_requests: [] },
  files: [planAttachmentOne],
};

const planFeedData: PlanFeedEntry[] = [
  {
    type: "authored",
    update: {
      id: "plan-upd-1",
      plan_id: samplePlan.id,
      brief: "Plan-only checkpoint reached",
      reported_at: "2026-12-18T12:00:00Z",
      updated_at: "2026-12-18T12:00:00Z",
      editing_agent: null,
      supporting_document_id: null,
      details: null,
    },
  },
];

beforeEach(() => {
  localStorage.clear();
  resizeListeners.clear();
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    const record = (args ?? {}) as Record<string, unknown>;
    if (command === "show_ticket") {
      return record.reference === ticketBeta.reference
        ? ticketBeta
        : ticketAlpha;
    }
    if (command === "ticket_attachments") {
      return record.reference === ticketBeta.reference
        ? []
        : [ticketAttachmentOne, ticketAttachmentTwo];
    }
    if (command === "ticket_documents") return [];
    if (command === "contextual_relationships") {
      const emptyPage = { items: [], next_offset: null };
      return {
        relationships: {
          parent: null,
          children: emptyPage,
          children_progress: { total: 0, done: 0 },
          prerequisites: {
            items: [
              {
                reference: ticketBeta.reference,
                title: { text: ticketBeta.title },
                status: ticketBeta.status,
                trashed: false,
                unresolved: true,
              },
            ],
            next_offset: null,
          },
          blocking: emptyPage,
          related: emptyPage,
          discovered_while: emptyPage,
          discoveries: emptyPage,
          duplicate_of: null,
          duplicates: emptyPage,
        },
      };
    }
    if (command === "ticket_evidence") return { total: 0, items: [] };
    if (command === "ticket_activity") return [];
    if (command === "ticket_backlinks") return [];
    if (command === "ticket_runs") return [];
    if (command === "reminder") return null;
    if (command === "is_following") return false;
    if (command === "set_following") return null;
    if (command === "plan_record") return planRecordData;
    if (command === "plan_record_feed") return planFeedData;
    if (command === "show_plan") return planViewData;
    // Member tickets' side of the Plan, read through the existing Plan APIs.
    if (command === "plan_activity")
      return [
        {
          kind: "status",
          reference: ticketAlpha.reference,
          title: "Cache fix",
          timestamp: "2026-12-18T12:30:00Z",
          editing_agent: null,
          from: "Todo",
          to: "In progress",
        },
      ];
    if (command === "plan_files")
      return [
        {
          reference: ticketAlpha.reference,
          title: ticketAlpha.title,
          status: ticketAlpha.status,
          files: [ticketAttachmentOne],
        },
      ];
    // Every file is downloaded on this computer, so previews read its bytes.
    if (command === "attachment_availability")
      return ((record.ids as string[] | undefined) ?? []).map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (
      command === "attachment_preview" ||
      command === "attachment_file_view"
    ) {
      const attachment = [
        ticketAttachmentOne,
        ticketAttachmentTwo,
        planAttachmentOne,
      ].find((file) => file.id === record.id);
      if (!attachment)
        throw new Error(`Unexpected preview file ${String(record.id)}`);
      const text = `Preview body of ${attachment.display_name}`;
      if (command === "attachment_file_view")
        return { view: { kind: "text", text } };
      return {
        attachment,
        status: "available",
        media_type: null,
        message: null,
        can_open: true,
        text_excerpt: {
          text,
          truncated: false,
        },
        usage: { total: 1, legacy_drafts_pending: false, entries: [] },
      };
    }
    return bridgeDefault(command, args as { id?: string; reference?: string });
  });
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  resizeListeners.clear();
  vi.restoreAllMocks();
});

function PlanWorkspaceHarness() {
  const { width, connect } = useContainerWidth<HTMLDivElement>();
  const mainTabs = useMainObjectTabs();
  const panelState = useMainObjectPanelState(mainTabs);
  const store = useMainObjectTabStore("plan", samplePlan.id);
  const panelWidth = clampTabsPanelWidth(panelState.width, width);
  const mainRef = useRef<HTMLDivElement>(null);
  const tabsLayout = useRecordTabsLayout({
    store,
    open: panelState.open,
    canvasWidth: width,
    panelWidth,
    mainRef,
    setPanelOpen: mainTabs.registry.setPanelOpen,
  });
  const tabsPanelOpen = tabsLayout.open;
  const { detailsDocked, detailsOpen, toggleDetails, closeDetails } =
    useMainObjectDetailsState({
      canvasWidth: width,
      tabsPanelOpen,
      panelWidth,
      defaultOpen: false,
      enabled: true,
    });
  const planHeaderState = usePlanHeaderState(samplePlan.id);
  const planState = {
    view: planViewData,
    loadError: null,
    reload: () => {},
    pending: false,
    adding: false,
    setAdding: () => {},
    apply: async () => true,
  };
  return (
    <div
      ref={connect}
      className="main-object-workspace"
      data-testid="plan-workspace-harness"
    >
      <div ref={mainRef} className="main-object-main">
        <MainObjectAttachmentOpenerContext.Provider
          value={(file) =>
            store.open({
              kind: "attachment",
              title: file.display_name,
              target: { id: file.id, initial: file },
            })
          }
        >
          <PlanHeader
            plan={samplePlan}
            plans={[samplePlan]}
            state={planState as never}
            mode="overview"
            onModeChange={() => {}}
            onShowTicketView={() => {}}
            edit={planHeaderState}
            detailsOpen={detailsOpen}
            detailsId="plan-details-panel"
            onToggleDetails={toggleDetails}
            tabsOpen={tabsPanelOpen}
            onToggleTabs={tabsLayout.togglePanel}
          />
          <PlanOverview
            plan={samplePlan}
            plans={[samplePlan]}
            state={planState as never}
            work={null}
            projects={[sharedProject]}
            selected={null}
            onOpen={() => {}}
            paneRef={{ current: null }}
            activityVisible
            onActivitySeen={() => {}}
            narrow={width > 0 && width - (tabsPanelOpen ? panelWidth : 0) < 800}
          />
        </MainObjectAttachmentOpenerContext.Provider>
        {detailsOpen && detailsDocked && (
          <MainObjectDetailsPopover
            id="plan-details-panel"
            open
            onClose={closeDetails}
            returnFocus={{ current: null }}
          >
            <PlanDetailsSidebar plan={samplePlan} view={planViewData} />
          </MainObjectDetailsPopover>
        )}
      </div>
      {detailsOpen && !detailsDocked && (
        <aside
          id="plan-details-panel"
          className="main-details-column"
          data-details-column=""
          aria-label="Plan details"
        >
          <PlanDetailsSidebar plan={samplePlan} view={planViewData} />
        </aside>
      )}
      <MainObjectTabsPanel
        owner={{ kind: "plan", id: samplePlan.id, label: samplePlan.name }}
        store={store}
        open={tabsPanelOpen}
        width={panelWidth}
        canvasWidth={width}
        expanded={tabsLayout.expanded}
        returnTo={tabsLayout.singlePane ? samplePlan.name : undefined}
        onWidthChange={mainTabs.registry.setPanelWidth}
        onToggleExpand={tabsLayout.toggle}
        onRestoreExpanded={tabsLayout.restore}
        onOpenPanel={tabsLayout.openPanel}
      />
    </div>
  );
}

describe("Main objects: Ticket, Plan, and Chat Details + Tabs", () => {
  test("Ticket header ends with the Tabs toggle (no Details), and its files open as preview tabs", async () => {
    const user = userEvent.setup();
    const chatClient = createMockChatClient({
      chats: [
        {
          chat: chatState({
            id: "chat-linked-1",
            title: "Ticket implementation Chat",
            folder: { path: sharedProject.path!, missing: false },
            links: [
              {
                kind: "ticket",
                id: ticketAlpha.id,
                reference: ticketAlpha.reference,
                title: ticketAlpha.title,
                status: ticketAlpha.status,
              },
            ],
          }),
          items: [],
        },
      ],
    });

    const { container } = render(
      <TooltipProvider>
        <TestReads primed={{ ticket: ticketAlpha }}>
          <ChatClientContext value={chatClient}>
            <ChatProvider>
              <MainObjectTabsProvider>
                <StatusLineRegion>
                  <TicketDetails
                    selected={ticketAlpha.reference}
                    opened={[ticketAlpha.reference]}
                    mention={null}
                    expanded
                    onExpand={vi.fn()}
                    onReturn={vi.fn()}
                    setSelected={vi.fn()}
                    onMentionReady={vi.fn()}
                    onClearMention={vi.fn()}
                    projects={[sharedProject]}
                    plans={[samplePlan]}
                  />
                </StatusLineRegion>
              </MainObjectTabsProvider>
            </ChatProvider>
          </ChatClientContext>
        </TestReads>
      </TooltipProvider>,
    );

    const workspaceEl = container.querySelector(".main-object-workspace")!;
    setElementWidth(workspaceEl, 1400);

    // A ticket on its own page has the Tabs toggle at the end of its header and
    // no Details button or column (the page shows its own properties).
    const header = container.querySelector(".detail-header") as HTMLElement;
    const headerButtons = within(header).getAllByRole("button");
    expect(headerButtons.at(-1)?.getAttribute("aria-label")).toBe("Tabs");
    expect(
      within(header).getByRole("button", { name: "Ticket actions" }),
    ).toBeTruthy();
    expect(
      within(header).queryByRole("button", { name: "Details" }),
    ).toBeNull();
    expect(
      screen.queryByRole("complementary", { name: "Ticket details" }),
    ).toBeNull();

    // Opening files from TicketFiles opens a single italic preview tab in the Ticket's Tabs panel.
    const firstFileBtn = await screen.findByRole("button", {
      name: /ticket-spec\.md/i,
    });
    await user.click(firstFileBtn);
    const tabsPanel = await screen.findByRole("complementary", {
      name: "Tabs",
    });
    const firstTab = within(tabsPanel).getByRole("tab", {
      name: "ticket-spec.md",
    });
    expect(firstTab.closest(".tabs-tab")?.classList.contains("preview")).toBe(
      true,
    );
    expect(
      await within(tabsPanel).findByText("Preview body of ticket-spec.md"),
    ).toBeTruthy();

    // Double-click keeps the first tab; opening a second file adds an italic preview beside it.
    fireEvent.doubleClick(firstTab);
    expect(firstTab.closest(".tabs-tab")?.classList.contains("preview")).toBe(
      false,
    );

    const secondFileBtn = await screen.findByRole("button", {
      name: /ticket-trace\.log/i,
    });
    await user.click(secondFileBtn);
    expect(
      within(tabsPanel).getByRole("tab", { name: "ticket-spec.md" }),
    ).toBeTruthy();
    const secondTab = within(tabsPanel).getByRole("tab", {
      name: "ticket-trace.log",
    });
    expect(secondTab.closest(".tabs-tab")?.classList.contains("preview")).toBe(
      true,
    );

    setElementWidth(workspaceEl, 480);
    const back = screen.getByRole("button", {
      name: `Back to ${ticketAlpha.title}`,
    });
    expect(screen.queryByRole("separator", { name: "Resize Tabs" })).toBeNull();
    await user.click(back);
    expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
    const toggle = within(header).getByRole("button", { name: "Tabs" });
    await user.click(toggle);
    expect(screen.getByRole("tab", { name: "ticket-spec.md" })).toBeTruthy();
    await user.click(
      screen.getByRole("button", { name: "Close ticket-trace.log" }),
    );
    await user.click(
      screen.getByRole("button", { name: "Close ticket-spec.md" }),
    );
    expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
    await waitFor(() => expect(document.activeElement).toBe(toggle));
  });

  test("Plan has Progress/Spec/Latest update/Recent changes/Files from tickets Details, ADR 0043 separation, Plan|Tickets accessibility, and its own File preview tabs", async () => {
    const user = userEvent.setup();
    const chatClient = createMockChatClient();

    render(
      <TooltipProvider>
        <TestReads>
          <ChatClientContext value={chatClient}>
            <ChatProvider>
              <MainObjectTabsProvider>
                <StatusLineRegion>
                  <PlanWorkspaceHarness />
                </StatusLineRegion>
              </MainObjectTabsProvider>
            </ChatProvider>
          </ChatClientContext>
        </TestReads>
      </TooltipProvider>,
    );

    const workspaceEl = screen.getByTestId("plan-workspace-harness");
    setElementWidth(workspaceEl, 1400);

    // Plan header ends with Plan actions, Details, Tabs.
    const planHeader = workspaceEl.querySelector(".plan-header") as HTMLElement;
    const buttons = within(planHeader).getAllByRole("button");
    const tail = buttons
      .slice(-3)
      .map((b) => b.getAttribute("aria-label") || b.textContent);
    expect(tail).toEqual(["Plan actions", "Details", "Tabs"]);

    // A wide canvas keeps Progress, Spec and member changes alongside the Plan.
    await user.click(
      within(planHeader).getByRole("button", { name: "Details" }),
    );
    const detailsColumn = await screen.findByRole("complementary", {
      name: "Plan details",
    });
    expect(within(detailsColumn).getByText("Progress")).toBeTruthy();
    expect(within(detailsColumn).getByText("3 of 7 done")).toBeTruthy();
    expect(
      within(detailsColumn).getByRole("button", { name: /^Spec/ }),
    ).toBeTruthy();
    expect(
      within(detailsColumn).getByText("Tabs Main Objects Spec"),
    ).toBeTruthy();
    // The Plan's own latest update; Recent changes are the member tickets'.
    expect(
      (
        await within(detailsColumn).findAllByText(
          "Plan-only checkpoint reached",
        )
      )[0],
    ).toBeTruthy();
    expect(await within(detailsColumn).findByText("Cache fix")).toBeTruthy();
    // ADR 0043: member ticket files are a separate, labelled "Files from
    // tickets" group in Details, never part of the Plan's own Files.
    const ticketFiles = within(
      await within(detailsColumn).findByRole("region", {
        name: "Files from tickets",
      }),
    );
    expect(ticketFiles.getByText("ticket-spec.md")).toBeTruthy();
    expect(ticketFiles.getByText(ticketAlpha.reference)).toBeTruthy();
    expect(within(detailsColumn).getAllByText("ticket-spec.md")).toHaveLength(
      1,
    );

    setElementWidth(workspaceEl, 919);
    expect(
      screen.queryByRole("complementary", { name: "Plan details" }),
    ).toBeNull();
    expect(
      within(planHeader)
        .getByRole("button", { name: "Details" })
        .getAttribute("aria-expanded"),
    ).toBe("false");
    setElementWidth(workspaceEl, 920);
    expect(
      await screen.findByRole("complementary", { name: "Plan details" }),
    ).toBeTruthy();
    setElementWidth(workspaceEl, 1300);

    // The Plan's record is the Plan segment.
    await user.click(screen.getByRole("radio", { name: "Plan" }));
    expect(
      screen
        .queryAllByRole("button", { name: /ticket-spec\.md/i })
        .filter((button) => !button.closest("[data-details-column]")),
    ).toHaveLength(0);

    // Open Plan-owned file -> opens in Plan's Tabs panel.
    const planFileBtn = await screen.findByRole("button", {
      name: /plan-roadmap\.md/i,
    });
    await user.click(planFileBtn);
    const tabsPanel = await screen.findByRole("complementary", {
      name: "Tabs",
    });
    expect(
      within(tabsPanel).getByRole("tab", { name: "plan-roadmap.md" }),
    ).toBeTruthy();
    expect(
      await within(tabsPanel).findByText("Preview body of plan-roadmap.md"),
    ).toBeTruthy();

    // Narrow canvas (< 800px main column with Tabs open): Plan | Tickets segmented switch stays accessible
    // and Details opens on demand as a docked role="dialog" popover.
    setElementWidth(workspaceEl, 920);
    expect(screen.getByRole("radio", { name: "Plan" })).toBeTruthy();
    expect(screen.getByRole("radio", { name: /Tickets/ })).toBeTruthy();
    await user.click(
      within(planHeader).getByRole("button", { name: "Details" }),
    );
    expect(await screen.findByRole("dialog", { name: "Details" })).toBeTruthy();

    await user.keyboard("{Escape}");
    setElementWidth(workspaceEl, 480);
    await user.click(
      screen.getByRole("button", { name: `Back to ${samplePlan.name}` }),
    );
    expect(
      screen.getByRole("radio", { name: "Plan", checked: true }),
    ).toBeTruthy();
    expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  });

  test("moving across Chat, Ticket, and Plan keeps Tabs open with independent per-owner tabs; ordinary pages close it; restart restores tabs while ADR 0039 history stays session-only", async () => {
    const user = userEvent.setup();
    const chatClient = createMockChatClient({
      chats: [
        {
          chat: chatState({
            id: "chat-shared-1",
            title: "Shared folder Chat",
            folder: { path: sharedProject.path!, missing: false },
          }),
          items: [],
        },
      ],
    });
    const extensions: MainObjectTabsExtensions = {
      hasRunningTerminal: (owner) =>
        owner.kind === "ticket" && owner.id === ticketAlpha.reference,
      renderNewTabControl: ({ owner }) => (
        <button type="button" aria-label={`New tab for ${owner.kind}`}>
          +
        </button>
      ),
      stageRenderers: {
        terminal: ({ tab }) => <div>Terminal stage: {tab.title}</div>,
      },
    };

    type Surface =
      "chat" | "ticketA" | "ticketB" | "plan" | "documents" | "settings";

    function MultiSurfaceShell() {
      const nav = useNavigation();
      const [surface, setSurface] = useState<Surface>("chat");
      const mainTabs = useMainObjectTabs();

      const go = (next: Surface) => {
        const wasMain =
          surface === "chat" ||
          surface === "ticketA" ||
          surface === "ticketB" ||
          surface === "plan";
        const isOrdinary = next === "documents" || next === "settings";
        setSurface(next);
        if (next === "documents") nav.goTo("documents");
        else if (next === "settings") nav.goTo("settings");
        else if (next === "chat") nav.goTo("chats");
        else nav.goTo("tickets");
        if (wasMain && isOrdinary) {
          mainTabs.registry.setPanelOpen(false);
        }
      };

      return (
        <div>
          <nav aria-label="Switch surface">
            <button type="button" onClick={() => go("chat")}>
              Go Chat
            </button>
            <button type="button" onClick={() => go("ticketA")}>
              Go Ticket A
            </button>
            <button type="button" onClick={() => go("ticketB")}>
              Go Ticket B
            </button>
            <button type="button" onClick={() => go("plan")}>
              Go Plan
            </button>
            <button type="button" onClick={() => go("documents")}>
              Go Documents
            </button>
            <button type="button" onClick={() => go("settings")}>
              Go Settings
            </button>
          </nav>
          <span data-testid="nav-current-view">{nav.place.view}</span>
          {surface === "chat" && (
            <ChatDetail
              id="chat-shared-1"
              visible
              expanded={false}
              single={false}
              returnLabel="Chats"
              onExpand={() => {}}
              onReturn={() => {}}
              onClose={() => {}}
            />
          )}
          {surface === "ticketA" && (
            <TicketDetails
              selected={ticketAlpha.reference}
              opened={[ticketAlpha.reference]}
              mention={null}
              expanded
              onExpand={() => {}}
              onReturn={() => {}}
              setSelected={() => {}}
              onMentionReady={() => {}}
              onClearMention={() => {}}
              projects={[sharedProject]}
              plans={[samplePlan]}
            />
          )}
          {surface === "ticketB" && (
            <TicketDetails
              selected={ticketBeta.reference}
              opened={[ticketBeta.reference]}
              mention={null}
              expanded
              onExpand={() => {}}
              onReturn={() => {}}
              setSelected={() => {}}
              onMentionReady={() => {}}
              onClearMention={() => {}}
              projects={[sharedProject]}
              plans={[samplePlan]}
            />
          )}
          {surface === "plan" && <PlanWorkspaceHarness />}
          {surface === "documents" && <main>Documents library</main>}
          {surface === "settings" && <main>Settings view</main>}
        </div>
      );
    }

    function renderApp() {
      return render(
        <TooltipProvider>
          <TestReads primed={{ ticket: ticketAlpha }}>
            <ChatClientContext value={chatClient}>
              <ChatProvider>
                <MainObjectTabsProvider extensions={extensions}>
                  <StatusLineRegion>
                    <MultiSurfaceShell />
                  </StatusLineRegion>
                </MainObjectTabsProvider>
              </ChatProvider>
            </ChatClientContext>
          </TestReads>
        </TooltipProvider>,
      );
    }

    const { unmount } = renderApp();

    // Start on Chat, open Tabs panel.
    const chatTabsBtn = await screen.findByRole("button", { name: "Tabs" });
    await user.click(chatTabsBtn);
    expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "New tab for chat" }),
    ).toBeTruthy();

    // Switch Chat -> Ticket A: panel stays open, shows Ticket A's own Tabs & alive terminal dot & slot.
    await user.click(screen.getByRole("button", { name: "Go Ticket A" }));
    expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "New tab for ticket" }),
    ).toBeTruthy();
    expect(
      document.querySelector(
        '[data-slot="status-dot"][data-tone="monitoring"]',
      ),
    ).toBeTruthy();

    // Open a file tab on Ticket A.
    const fileBtn = await screen.findByRole("button", {
      name: /ticket-spec\.md/i,
    });
    await user.click(fileBtn);
    expect(screen.getByRole("tab", { name: "ticket-spec.md" })).toBeTruthy();

    // Switch Ticket A -> Ticket B (same shared folder /work/ticketd): panel stays open, Ticket B has independent (empty) tabs!
    await user.click(screen.getByRole("button", { name: "Go Ticket B" }));
    const ticketBPanel = screen.getByRole("complementary", { name: "Tabs" });
    expect(
      within(ticketBPanel).queryByRole("tab", { name: "ticket-spec.md" }),
    ).toBeNull();
    expect(within(ticketBPanel).getByText("No tabs yet")).toBeTruthy();

    // Switch Ticket B -> Plan: panel stays open; open Plan's own file tab.
    await user.click(screen.getByRole("button", { name: "Go Plan" }));
    await user.click(await screen.findByRole("radio", { name: "Plan" }));
    const planFileBtn = await screen.findByRole("button", {
      name: /plan-roadmap\.md/i,
    });
    await user.click(planFileBtn);
    expect(screen.getByRole("tab", { name: "plan-roadmap.md" })).toBeTruthy();

    // Switch Plan -> Documents (ordinary page): hides Tabs button and closes panel without wiping saved tabs.
    await user.click(screen.getByRole("button", { name: "Go Documents" }));
    expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Tabs" })).toBeNull();
    expect(screen.getByTestId("nav-current-view").textContent).toBe(
      "documents",
    );

    // Switch Documents -> Settings (ordinary page): still no Tabs button or panel.
    await user.click(screen.getByRole("button", { name: "Go Settings" }));
    expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Tabs" })).toBeNull();
    expect(screen.getByTestId("nav-current-view").textContent).toBe("settings");

    // Simulate app restart (unmount & remount fresh app instance):
    // 1. ADR 0039 window history & Places are session-only -> resets to default "tickets" view.
    // 2. Ticket A and Plan saved tabs persist on this computer and restore cleanly!
    unmount();
    renderApp();
    expect(screen.getByTestId("nav-current-view").textContent).toBe("tickets");

    await user.click(screen.getByRole("button", { name: "Go Ticket A" }));
    await user.click(screen.getByRole("button", { name: "Tabs" }));
    expect(screen.getByRole("tab", { name: "ticket-spec.md" })).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Go Plan" }));
    expect(screen.getByRole("tab", { name: "plan-roadmap.md" })).toBeTruthy();
  });
});
