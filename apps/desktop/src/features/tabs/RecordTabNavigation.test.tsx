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
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { ReturnCrumb } from "@/components/ui/list-header";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useNavigation, type Place } from "@/app/navigation";
import { useHistoryKeys } from "@/app/use-history-keys";
import { ChatDetail } from "@/features/chats/ChatDetail";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatClientContext } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { useChatFeature } from "@/features/chats/use-chats";
import { PlanNavigation } from "@/features/documents/navigation";
import { PlanDetailsSidebar } from "@/features/plans/PlanDetailsSidebar";
import { PlanHeader } from "@/features/plans/PlanHeader";
import { PlanOverview } from "@/features/plans/PlanOverview";
import { overviewWork as projectOverviewWork } from "@/features/plans/plan-overview-work";
import { usePlanHeaderState } from "@/features/plans/usePlanHeaderState";
import { usePlanView } from "@/features/plans/usePlanView";
import {
  MainObjectDetailsPopover,
  MainObjectOwnerKeyContext,
  MainObjectTabsPanel,
  MainObjectTabsProvider,
  clampTabsPanelWidth,
  clearMainObjectViewMemory,
  createMainObjectTabsRegistry,
  createRecordTabExtension,
  mainObjectKey,
  useContainerWidth,
  useMainObjectDetailsState,
  useMainObjectPanelState,
  useMainObjectTabStore,
  useMainObjectTabs,
  type RecordClickOptions,
  type RecordTabTarget,
} from "@/features/tabs";
import { TicketDetails } from "@/features/tickets/TicketDetails";
import { TicketNavigation } from "@/features/tickets/navigation";
import { ReadingPlaceContext } from "@/features/tickets/reading-place";
import { ALL_TICKETS, ticketScopeKey } from "@/features/tickets/tickets-place";
import type { Project, Ticket } from "@/lib/api/client";
import type { Plan, View } from "@/lib/api/plans";
import type { PlanFeedEntry, PlanRecord } from "@/lib/api/plan-records";
import type { LatestUpdate } from "@/lib/api/progress";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";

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

const projectOne: Project = {
  id: "proj-1",
  name: "ticketd",
  path: "/work/ticketd",
  paths: ["/work/ticketd"],
  archived: false,
};

const planOne: Plan = {
  id: "plan-1",
  name: "Tabs rollout",
  purpose: "Follow tickets and Plans without losing your place",
  archived: false,
};

function makeInitialTickets(): Record<string, Ticket> {
  return {
    "T-UB412": {
      id: "ticket-412",
      reference: "T-UB412",
      title: "Fix cache after sign-in",
      body: "Related work: [T-UB413](ticketd://ticket/T-UB413), [Tabs rollout](ticketd://plan/plan-1), and [Sign-in chat](ticketd://chat/chat-1).",
      status: "In progress",
      tags: ["ui"],
      project_id: projectOne.id,
      plan_id: planOne.id,
      trashed: false,
      availability: null,
      parent: null,
      children: [],
      prerequisites: [],
      updated_at: "2026-12-18T10:00:00Z",
    },
    "T-UB413": {
      id: "ticket-413",
      reference: "T-UB413",
      title: "Reset saved filters",
      body: "Depends on [T-UB412](ticketd://ticket/T-UB412).",
      status: "Todo",
      tags: ["desktop-shell"],
      project_id: projectOne.id,
      plan_id: planOne.id,
      trashed: false,
      availability: null,
      parent: null,
      children: [],
      prerequisites: [],
      updated_at: "2026-12-18T10:05:00Z",
    },
  };
}

let ticketStore: Record<string, Ticket> = {};
let activityByTicket: Record<string, LatestUpdate[]> = {};
let planData: Plan = { ...planOne };

function buildPlanView(): View {
  const t412 = ticketStore["T-UB412"]!;
  const t413 = ticketStore["T-UB413"]!;
  const groupOf = (status: string) =>
    status === "Done"
      ? ("Done" as const)
      : status === "In review"
        ? ("In review" as const)
        : status === "In progress"
          ? ("In progress" as const)
          : ("Ready" as const);
  return {
    plan: { ...planData, spec_document_id: null },
    counts: {
      todo: t413.status === "Todo" ? 1 : 0,
      in_progress:
        (t412.status === "In progress" ? 1 : 0) +
        (t413.status === "In progress" ? 1 : 0),
      in_review:
        (t412.status === "In review" ? 1 : 0) +
        (t413.status === "In review" ? 1 : 0),
      done: (t412.status === "Done" ? 1 : 0) + (t413.status === "Done" ? 1 : 0),
      duplicate: 0,
      canceled: 0,
    },
    members: [
      {
        id: t412.id,
        reference: t412.reference,
        title: t412.title,
        status: t412.status,
        project_id: t412.project_id,
        availability: "Ready",
        parent: null,
        children: [],
        prerequisites: [],
        updated_at: t412.updated_at ?? null,
        latest_update: t412.latest_update ?? null,
      },
      {
        id: t413.id,
        reference: t413.reference,
        title: t413.title,
        status: t413.status,
        project_id: t413.project_id,
        availability: "Ready",
        parent: null,
        children: [],
        prerequisites: [],
        updated_at: t413.updated_at ?? null,
        latest_update: t413.latest_update ?? null,
      },
    ],
    latest_updates: {},
    status_since: {},
    pull_request: null,
    work: {
      wrap_up: null,
      members: {
        "T-UB412": {
          group: groupOf(t412.status),
          unblocks: 0,
          waits_on: [],
          section_order: 0,
          strip_order: 0,
        },
        "T-UB413": {
          group: groupOf(t413.status),
          unblocks: 0,
          waits_on: [],
          section_order: 1,
          strip_order: 1,
        },
      },
    },
    work_summary: null,
    documents: [],
  };
}

const planRecordData: PlanRecord = {
  plan_id: planOne.id,
  latest_update: null,
  update_count: 0,
  event_count: 0,
  seen_through: null,
  unread: false,
  evidence: { total: 0, items: [], proof: [], pull_requests: [] },
  files: [],
};

const planFeedData: PlanFeedEntry[] = [];

beforeEach(() => {
  localStorage.clear();
  clearMainObjectViewMemory();
  resizeListeners.clear();
  ticketStore = makeInitialTickets();
  activityByTicket = { "T-UB412": [], "T-UB413": [] };
  planData = { ...planOne };

  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    const payload = (args ?? {}) as Record<string, unknown>;
    if (command === "show_ticket") {
      const ref = String(payload.reference ?? "T-UB412");
      return ticketStore[ref] ?? ticketStore["T-UB412"];
    }
    if (command === "change_ticket") {
      const ref = String(payload.reference ?? "");
      const patch = (payload.patch ?? payload) as Record<string, unknown>;
      const current = ticketStore[ref];
      if (!current) throw new Error(`Unknown ticket ${ref}`);
      const next: Ticket = {
        ...current,
        ...(typeof patch.status === "string" && { status: patch.status }),
        ...(typeof patch.title === "string" && { title: patch.title }),
        ...(typeof patch.body === "string" && { body: patch.body }),
        updated_at: new Date().toISOString(),
      };
      ticketStore[ref] = next;
      return next;
    }
    if (command === "add_progress" || command === "add_ticket_update") {
      const ref = String(payload.reference ?? "");
      const brief = String(payload.brief ?? "");
      const now = new Date().toISOString();
      const entry: LatestUpdate = {
        activity_id: `upd-${Date.now()}`,
        brief: { text: brief, truncated: false },
        reported_at: now,
        updated_at: now,
        editing_agent: null,
        supporting_document_id: null,
        origin: {
          id: "orig-1",
          created_at: now,
          actor: "user",
          device_label: "Test Mac",
          checkout_label: "ticketd",
          channel: "desktop",
          source_label: null,
        },
      };
      activityByTicket[ref] = [...(activityByTicket[ref] ?? []), entry];
      const current = ticketStore[ref];
      if (current) {
        ticketStore[ref] = {
          ...current,
          latest_update: {
            activity_id: entry.activity_id,
            reported_at: entry.reported_at,
            editing_agent: null,
          },
          updated_at: entry.reported_at,
        };
      }
      return entry;
    }
    if (command === "ticket_activity") {
      const ref = String(payload.reference ?? "");
      return (activityByTicket[ref] ?? []).map((update) => ({
        kind: "update",
        update,
      }));
    }
    if (command === "list_progress") {
      const ref = String(payload.reference ?? "");
      return activityByTicket[ref] ?? [];
    }
    if (command === "ticket_attachments") return [];
    if (command === "ticket_documents") return [];
    if (command === "ticket_evidence") return { total: 0, items: [] };
    if (command === "ticket_backlinks") return [];
    if (command === "ticket_runs") return [];
    if (command === "reminder") return null;
    if (command === "is_following") return false;
    if (command === "set_following") return null;
    if (command === "contextual_relationships") {
      const ref = String(payload.reference ?? "T-UB412");
      const otherRef = ref === "T-UB412" ? "T-UB413" : "T-UB412";
      const other = ticketStore[otherRef]!;
      const emptyPage = { items: [], next_offset: null };
      return {
        relationships: {
          parent: null,
          children: emptyPage,
          children_progress: { total: 0, done: 0 },
          prerequisites: {
            items: [
              {
                reference: other.reference,
                title: { text: other.title },
                status: other.status,
                trashed: false,
                unresolved: other.status !== "Done",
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
    if (command === "show_plan") return buildPlanView();
    if (command === "plan_record") return planRecordData;
    if (command === "plan_record_feed") return planFeedData;
    if (command === "set_plan_purpose") {
      planData = { ...planData, purpose: String(payload.purpose ?? "") };
      return planData;
    }
    return bridgeDefault(command, args as { id?: string; reference?: string });
  });
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  clearMainObjectViewMemory();
  resizeListeners.clear();
  vi.restoreAllMocks();
});

function createTestChatClient() {
  return createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "chat-1",
          title: "Fix the cache after sign-in",
          folder: { path: "/work/ticketd", missing: false },
          links: [
            {
              kind: "ticket",
              id: "ticket-412",
              reference: "T-UB412",
              title: "Fix cache after sign-in",
              status: "In progress",
            },
            {
              kind: "plan",
              id: "plan-1",
              title: "Tabs rollout",
            },
          ],
        }),
        items: [
          {
            kind: "response",
            id: "resp-1",
            at: "2026-12-18T10:00:00Z",
            text: "Check [T-UB412](ticketd://ticket/T-UB412) and [Tabs rollout](ticketd://plan/plan-1).",
            state: "complete",
          },
          {
            kind: "files",
            id: "rep-1",
            at: "2026-12-18T10:01:00Z",
            turn_id: "turn-1",
            state: "ended",
            files: [
              {
                path: "src/cache.ts",
                open_path: "/work/ticketd/src/cache.ts",
                kind: "modified",
                confirmed: true,
                added_lines: 4,
                removed_lines: 1,
              },
            ],
          },
        ],
      },
    ],
  });
}

function PlanMainObjectHarness({
  plan,
  projects,
  plans,
  onPromoteRecord,
}: {
  plan: Plan;
  projects: Project[];
  plans: Plan[];
  onPromoteRecord: (target: RecordTabTarget) => void;
}) {
  const mainTabs = useMainObjectTabs();
  const panelState = useMainObjectPanelState(mainTabs);
  const store = useMainObjectTabStore("plan", plan.id);
  const state = usePlanView(plan.id);
  const headerState = usePlanHeaderState(plan.id);
  const { width: layoutWidth, connect } = useContainerWidth<HTMLDivElement>();
  const paneRef = useRef<HTMLElement | null>(null);
  const work = useMemo(
    () => (state.view ? projectOverviewWork(state.view) : null),
    [state.view],
  );
  const planOwnerKey = mainObjectKey("plan", plan.id);
  const panelWidth = clampTabsPanelWidth(panelState.width, layoutWidth);
  const { detailsDocked, detailsOpen, toggleDetails, closeDetails } =
    useMainObjectDetailsState({
      canvasWidth: layoutWidth,
      tabsPanelOpen: panelState.open,
      panelWidth,
      defaultOpen: true,
      ownerKey: planOwnerKey,
    });
  const [expanded, setExpanded] = useState(false);

  const openTicketFromPlan = useCallback(
    (
      reference: string,
      _trigger?: HTMLElement,
      options?: RecordClickOptions,
    ) => {
      if (options?.promote) {
        onPromoteRecord({ recordKind: "ticket", reference });
        return;
      }
      store.open(
        {
          kind: "record",
          recordKind: "ticket",
          id: reference,
          reference,
          title: reference,
        },
        options?.keep ? { keep: true } : undefined,
      );
    },
    [onPromoteRecord, store],
  );

  return (
    <MainObjectOwnerKeyContext.Provider value={planOwnerKey}>
      <div
        ref={connect}
        data-testid="plan-workspace"
        className="main-object-workspace"
      >
        <div className="main-object-main">
          <PlanHeader
            plan={plan}
            plans={plans}
            state={state}
            mode="overview"
            onModeChange={() => {}}
            onShowTicketView={() => {}}
            edit={headerState}
            detailsOpen={detailsOpen}
            onToggleDetails={toggleDetails}
            tabsOpen={panelState.open}
            onToggleTabs={() => mainTabs.registry.togglePanel()}
          />
          <PlanOverview
            plan={plan}
            plans={plans}
            state={state}
            work={work}
            projects={projects}
            selected={null}
            onOpen={openTicketFromPlan}
            paneRef={paneRef}
            activityVisible
            onActivitySeen={() => {}}
          />
          {detailsOpen && detailsDocked && (
            <MainObjectDetailsPopover
              id="plan-details-pop"
              open
              onClose={closeDetails}
              returnFocus={{ current: null }}
            >
              <PlanDetailsSidebar
                plan={plan}
                view={state.view}
                onNavigate={closeDetails}
              />
            </MainObjectDetailsPopover>
          )}
        </div>
        {detailsOpen && !detailsDocked && (
          <aside className="main-details-column" aria-label="Plan details">
            <PlanDetailsSidebar plan={plan} view={state.view} />
          </aside>
        )}
        <MainObjectTabsPanel
          owner={{ kind: "plan", id: plan.id, label: plan.name }}
          store={store}
          open={panelState.open}
          width={panelWidth}
          canvasWidth={layoutWidth}
          expanded={expanded}
          onWidthChange={mainTabs.registry.setPanelWidth}
          onToggleExpand={() => setExpanded((current) => !current)}
          onOpenPanel={() => mainTabs.registry.setPanelOpen(true)}
        />
      </div>
    </MainObjectOwnerKeyContext.Provider>
  );
}

/**
 * Integrated harness connecting Chat, Ticket, and Plan main objects through
 * ADR 0039 `useNavigation` + `useHistoryKeys` + `MainObjectTabsProvider` +
 * `createRecordTabExtension`.
 */
function ThreeMainObjectsShell({
  initialOwner,
  chatClient,
}: {
  initialOwner:
    | { kind: "chat"; id: string }
    | { kind: "ticket"; reference: string }
    | { kind: "plan"; id: string };
  chatClient: ReturnType<typeof createMockChatClient>;
}) {
  const [registry] = useState(() => createMainObjectTabsRegistry());
  const readingScroll = useRef(new Map<string, number>());
  const readingPlace = useMemo(
    () => ({
      of: (ref: string) => readingScroll.current.get(ref) ?? 0,
      remember: (ref: string, top: number) =>
        void readingScroll.current.set(ref, top),
    }),
    [],
  );

  const [activeOwner, setActiveOwner] = useState(initialOwner);
  const arriveRef = useRef<(place: Place) => void>(undefined);
  const nav = useNavigation({
    onArrive: (place) => arriveRef.current?.(place),
  });
  useHistoryKeys(nav.back, nav.forward);

  // Sync initial owner into history step 0 on mount.
  const syncedInit = useRef(false);
  useEffect(() => {
    if (syncedInit.current) return;
    syncedInit.current = true;
    if (initialOwner.kind === "chat") {
      nav.goTo("chats", { key: initialOwner.id });
    } else if (initialOwner.kind === "ticket") {
      nav.openRecord("tickets", {
        key: ALL_TICKETS,
        record: initialOwner.reference,
      });
    } else {
      nav.openRecord("tickets", {
        key: ticketScopeKey({
          kind: "all",
          project: "all",
          plan: initialOwner.id,
        }),
        record: null,
      });
    }
  }, [initialOwner, nav]);

  useEffect(() => {
    arriveRef.current = (place) => {
      if (place.view === "chats") {
        setActiveOwner({ kind: "chat", id: place.key ?? "chat-1" });
      } else if (place.view === "tickets") {
        if (place.record) {
          setActiveOwner({ kind: "ticket", reference: place.record });
        } else {
          const planId = place.key?.split(":")[2] ?? planOne.id;
          setActiveOwner({ kind: "plan", id: planId || planOne.id });
        }
      }
    };
  });

  const promoteRecord = useCallback(
    (target: RecordTabTarget) => {
      const fromLabel =
        activeOwner.kind === "chat"
          ? "Chats"
          : activeOwner.kind === "ticket"
            ? activeOwner.reference
            : planOne.name;
      if (target.recordKind === "ticket") {
        setActiveOwner({ kind: "ticket", reference: target.reference });
        nav.openRecord("tickets", {
          key: ALL_TICKETS,
          record: target.reference,
          from: fromLabel,
          promote: true,
        });
        return;
      }
      setActiveOwner({ kind: "plan", id: target.id });
      nav.openRecord("tickets", {
        key: ticketScopeKey({ kind: "all", project: "all", plan: target.id }),
        record: null,
        from: fromLabel,
        promote: true,
      });
    },
    [activeOwner, nav],
  );

  const projects = useMemo(() => [projectOne], []);
  const plans = useMemo(() => [planOne], []);
  const extensions = useMemo(
    () =>
      createRecordTabExtension({
        projects,
        plans,
        onPromoteRecord: promoteRecord,
      }),
    [projects, plans, promoteRecord],
  );

  return (
    <TooltipProvider>
      <TestReads>
        <ChatClientContext.Provider value={chatClient}>
          <ChatProvider>
            <ChatRequestSync
              onOpenChat={(chatId) => {
                setActiveOwner({ kind: "chat", id: chatId });
                nav.goTo("chats", { key: chatId });
              }}
            />
            <MainObjectTabsProvider registry={registry} extensions={extensions}>
              <TicketNavigation.Provider
                value={(ref) =>
                  promoteRecord({ recordKind: "ticket", reference: ref })
                }
              >
                <PlanNavigation.Provider
                  value={(id) => promoteRecord({ recordKind: "plan", id })}
                >
                  <ReadingPlaceContext value={readingPlace}>
                    <StatusLineRegion>
                      <div data-testid="shell-header-bar">
                        <span data-testid="active-owner">
                          {activeOwner.kind === "chat"
                            ? `chat:${activeOwner.id}`
                            : activeOwner.kind === "ticket"
                              ? `ticket:${activeOwner.reference}`
                              : `plan:${activeOwner.id}`}
                        </span>
                        {nav.wayBack && (
                          <ReturnCrumb
                            origin={nav.wayBack.name}
                            onReturn={nav.back}
                          />
                        )}
                      </div>
                      {activeOwner.kind === "chat" && (
                        <ChatDetail
                          key={activeOwner.id}
                          id={activeOwner.id}
                          visible
                          expanded={false}
                          single={false}
                          onExpand={() => {}}
                          onReturn={() => {}}
                          onClose={() => {}}
                        />
                      )}
                      {activeOwner.kind === "ticket" && (
                        <TicketDetails
                          key={activeOwner.reference}
                          selected={activeOwner.reference}
                          mention={null}
                          expanded
                          onExpand={() => {}}
                          onReturn={nav.back}
                          setSelected={(ref) => {
                            if (ref) {
                              promoteRecord({
                                recordKind: "ticket",
                                reference: ref,
                              });
                            }
                          }}
                          opened={[activeOwner.reference]}
                          onMentionReady={() => {}}
                          onClearMention={() => {}}
                          projects={projects}
                          plans={plans}
                        />
                      )}
                      {activeOwner.kind === "plan" && (
                        <PlanMainObjectHarness
                          key={activeOwner.id}
                          plan={planOne}
                          projects={projects}
                          plans={plans}
                          onPromoteRecord={promoteRecord}
                        />
                      )}
                    </StatusLineRegion>
                  </ReadingPlaceContext>
                </PlanNavigation.Provider>
              </TicketNavigation.Provider>
            </MainObjectTabsProvider>
          </ChatProvider>
        </ChatClientContext.Provider>
      </TestReads>
    </TooltipProvider>
  );
}

function ChatRequestSync({
  onOpenChat,
}: {
  onOpenChat: (chatId: string) => void;
}) {
  const { chatRequest } = useChatFeature();
  const seen = useRef(0);
  useEffect(() => {
    if (!chatRequest || chatRequest.n === seen.current) return;
    seen.current = chatRequest.n;
    if (chatRequest.request.kind === "open") {
      onOpenChat(chatRequest.request.chatId);
    }
  }, [chatRequest, onOpenChat]);
  return null;
}

describe("T-UB772: Follow tickets and Plans without losing your place", () => {
  test("Chat shares one italic preview tab across files, Tickets, and Plans; double-click keeps it", async () => {
    const user = userEvent.setup();
    const chatClient = createTestChatClient();
    const { container } = render(
      <ThreeMainObjectsShell
        initialOwner={{ kind: "chat", id: "chat-1" }}
        chatClient={chatClient}
      />,
    );

    const layout = container.querySelector(".chat-layout")!;
    setElementWidth(layout, 1440);

    // Open Chat Details column to access Files and linked records.
    await user.click(await screen.findByRole("button", { name: /^Details$/i }));
    const fileRow = await screen.findByRole("button", { name: /cache\.ts/i });
    await user.click(fileRow);

    const panel = await waitFor(() => {
      const el = container.querySelector("[data-tabs-panel]");
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });

    // 1) File opens as italic preview tab.
    let tabs = within(panel).getAllByRole("tab");
    expect(tabs).toHaveLength(1);
    expect(tabs[0]?.closest("[data-preview]")).not.toBeNull();

    // 2) Plain-clicking Ticket reference in Chat Details replaces the single shared preview tab!
    const ticketLink = screen.getByRole("button", {
      name: /Open T-UB412 Fix cache after sign-in/i,
    });
    await user.click(ticketLink);

    await waitFor(() => {
      tabs = within(panel).getAllByRole("tab");
      expect(tabs).toHaveLength(1);
      expect(tabs[0]?.textContent).toContain("T-UB412");
      expect(tabs[0]?.closest("[data-preview]")).not.toBeNull();
    });

    // Sticky .reader-bar renders mono reference + Copy + Open ↗.
    const readerBar = panel.querySelector('[data-reader-bar="ticket"]');
    expect(readerBar).not.toBeNull();
    expect(readerBar?.textContent).toContain("T-UB412");
    expect(
      within(readerBar as HTMLElement).getByRole("button", {
        name: /Open T-UB412 as main view/i,
      }),
    ).toBeTruthy();

    // 3) Plain-clicking Plan reference replaces T-UB412 in the same preview slot!
    const planLink = screen.getByRole("button", {
      name: /Open the Plan Tabs rollout/i,
    });
    await user.click(planLink);

    await waitFor(() => {
      tabs = within(panel).getAllByRole("tab");
      expect(tabs).toHaveLength(1);
      expect(tabs[0]?.textContent).toContain("Tabs rollout");
      expect(tabs[0]?.closest("[data-preview]")).not.toBeNull();
    });

    // 4) Double-clicking the Plan preview tab keeps it (removes italic preview).
    await user.dblClick(tabs[0]!);
    await waitFor(() => {
      expect(tabs[0]?.closest("[data-preview]")).toBeNull();
    });

    // 5) Clicking T-UB412 now opens alongside the kept Plan tab as the new preview tab!
    await user.click(ticketLink);
    await waitFor(() => {
      const nextTabs = within(panel).getAllByRole("tab");
      expect(nextTabs).toHaveLength(2);
      expect(nextTabs[0]?.textContent).toContain("Tabs rollout");
      expect(nextTabs[0]?.closest("[data-preview]")).toBeNull();
      expect(nextTabs[1]?.textContent).toContain("T-UB412");
      expect(nextTabs[1]?.closest("[data-preview]")).not.toBeNull();
    });
  });

  test("Narrow Ticket tab edits keep the preview tab and persist mutations to the full record", async () => {
    const user = userEvent.setup();
    const chatClient = createTestChatClient();
    const { container } = render(
      <ThreeMainObjectsShell
        initialOwner={{ kind: "ticket", reference: "T-UB412" }}
        chatClient={chatClient}
      />,
    );

    const workspace = container.querySelector(".main-object-workspace")!;
    setElementWidth(workspace, 1440);

    // Open Ticket Details and click linked T-UB413 into the shared preview tab.
    await user.click(await screen.findByRole("button", { name: /^Details$/i }));
    const relLink = await screen.findByRole("button", {
      name: /T-UB413 · Reset saved filters/i,
    });
    await user.click(relLink);

    const panel = await waitFor(() => {
      const el = container.querySelector("[data-tabs-panel]");
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });

    const tab = within(panel).getByRole("tab", { name: /T-UB413/i });
    expect(tab.closest("[data-preview]")).not.toBeNull();

    // Wait for T-UB413's narrow TicketPage to finish loading inside the tab.
    await waitFor(() => {
      expect(within(panel).getByText("Reset saved filters")).toBeTruthy();
    });

    // Change T-UB413's status inside the narrow Ticket tab!
    const statusButton = within(panel).getByRole("button", {
      name: /Status: Todo/i,
    });
    await user.click(statusButton);
    const doneOption = await screen.findByRole("option", { name: /Done/i });
    await user.click(doneOption);

    // Real bridge mutation ran AND automatically kept the preview tab!
    await waitFor(() => {
      expect(ticketStore["T-UB413"]?.status).toBe("Done");
      const updatedTab = within(panel).getByRole("tab", { name: /T-UB413/i });
      expect(updatedTab.closest("[data-preview]")).toBeNull();
    });

    // Promote T-UB413 via Open ↗ and verify the full Ticket immediately shows Done!
    await user.click(
      within(panel).getByRole("button", {
        name: /Open T-UB413 as main view/i,
      }),
    );
    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "ticket:T-UB413",
      );
      expect(
        screen.getByRole("button", { name: /Status: Done/i }),
      ).toBeTruthy();
    });
  });

  test("Narrow Plan tab switches between Plan and Tickets, opens ticket tabs, and ⌘-click promotes", async () => {
    const user = userEvent.setup();
    const chatClient = createTestChatClient();
    const { container } = render(
      <ThreeMainObjectsShell
        initialOwner={{ kind: "ticket", reference: "T-UB412" }}
        chatClient={chatClient}
      />,
    );

    const workspace = container.querySelector(".main-object-workspace")!;
    setElementWidth(workspace, 1440);

    // Open Ticket Details and click the Plan property row to open Tabs rollout in a narrow tab.
    await user.click(await screen.findByRole("button", { name: /^Details$/i }));
    const planButton = await screen.findByRole("button", {
      name: /Open Plan Tabs rollout/i,
    });
    await user.click(planButton);

    const panel = await waitFor(() => {
      const el = container.querySelector("[data-tabs-panel]");
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });

    // Narrow Plan tab shows a sticky .reader-bar labelled "Plan" (the name is the H1).
    const planBar = panel.querySelector('[data-reader-bar="plan"]');
    expect(planBar?.textContent).toContain("Plan");

    // Keep the Plan tab so opening a ticket from it opens alongside it.
    const planTab = within(panel).getByRole("tab", { name: /Tabs rollout/i });
    await user.dblClick(planTab);

    // Switch narrow Plan tab from `Plan` to `Tickets`.
    const ticketsSwitch = await within(panel).findByRole("radio", {
      name: /Tickets/i,
    });
    await user.click(ticketsSwitch);

    // Clicking T-UB413 inside the Plan tab opens it as a preview tab in the current main object!
    const memberRow = await waitFor(() => {
      const el = panel.querySelector<HTMLButtonElement>(
        '[data-overview-reference="T-UB413"]',
      );
      expect(el).not.toBeNull();
      return el!;
    });
    await user.click(memberRow);

    await waitFor(() => {
      const tabs = within(panel).getAllByRole("tab");
      expect(tabs).toHaveLength(2);
      expect(tabs[1]?.textContent).toContain("T-UB413");
      expect(tabs[1]?.closest("[data-preview]")).not.toBeNull();
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "ticket:T-UB412",
      );
    });

    // Switch back to the kept Plan tab and ⌘-click T-UB413 -> promotes directly to main object!
    await user.click(within(panel).getByRole("tab", { name: /Tabs rollout/i }));
    const memberRowAgain = await waitFor(() => {
      const el = panel.querySelector<HTMLButtonElement>(
        '[data-overview-reference="T-UB413"]',
      );
      expect(el).not.toBeNull();
      return el!;
    });
    fireEvent.click(memberRowAgain, { metaKey: true });

    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "ticket:T-UB413",
      );
    });
  });

  test("Plan main object opens ticket rows into its shared preview tab and ⌘-click promotes", async () => {
    const user = userEvent.setup();
    const chatClient = createTestChatClient();
    const { container } = render(
      <ThreeMainObjectsShell
        initialOwner={{ kind: "plan", id: "plan-1" }}
        chatClient={chatClient}
      />,
    );

    const workspace = container.querySelector(
      '[data-testid="plan-workspace"]',
    )!;
    setElementWidth(workspace, 1440);

    // Plain click T-UB412 in Plan's ticket list -> opens in Plan's shared preview tab.
    const row412 = await waitFor(() => {
      const el = workspace.querySelector<HTMLButtonElement>(
        '[data-overview-reference="T-UB412"]',
      );
      expect(el).not.toBeNull();
      return el!;
    });
    await user.click(row412);

    const panel = await waitFor(() => {
      const el = container.querySelector("[data-tabs-panel]");
      expect(el).not.toBeNull();
      return el as HTMLElement;
    });
    expect(within(panel).getAllByRole("tab")).toHaveLength(1);
    expect(
      within(panel)
        .getByRole("tab", { name: /T-UB412/i })
        .closest("[data-preview]"),
    ).not.toBeNull();

    // Plain click T-UB413 replaces T-UB412 in the single preview slot.
    const row413 = workspace.querySelector<HTMLButtonElement>(
      '[data-overview-reference="T-UB413"]',
    )!;
    await user.click(row413);
    await waitFor(() => {
      const tabs = within(panel).getAllByRole("tab");
      expect(tabs).toHaveLength(1);
      expect(tabs[0]?.textContent).toContain("T-UB413");
    });

    // Ctrl-click T-UB412 promotes it directly to main object (with Back button!).
    fireEvent.click(row412, { ctrlKey: true });
    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "ticket:T-UB412",
      );
      expect(
        screen.getByRole("button", { name: /Back to Tabs rollout/i }),
      ).toBeTruthy();
    });
  });

  test("Open ↗ promotes with Back/Forward restoring owner, tabs, active tab, scroll, collapsed Details, and unsaved draft", async () => {
    const user = userEvent.setup();
    const chatClient = createTestChatClient();
    const { container } = render(
      <ThreeMainObjectsShell
        initialOwner={{ kind: "chat", id: "chat-1" }}
        chatClient={chatClient}
      />,
    );

    const layout = container.querySelector(".chat-layout")!;
    setElementWidth(layout, 1440);

    // 1) Prepare Chat state: unsaved draft, collapsed Details › Files section, two tabs (kept file + preview T-UB412).
    await user.click(await screen.findByRole("button", { name: /^Details$/i }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /cache\.ts/i })).toBeTruthy();
    });
    draftOf(chatClient, "chat-1").setText("Unsaved follow-up thought", []);

    // Open file tab & keep it.
    await user.click(screen.getByRole("button", { name: /cache\.ts/i }));
    const chatPanel = (await waitFor(() => {
      const el = container.querySelector("[data-tabs-panel]");
      expect(el).not.toBeNull();
      return el;
    })) as HTMLElement;
    await user.dblClick(
      within(chatPanel).getByRole("tab", { name: /cache\.ts/i }),
    );

    // Collapse the `Files` section in Chat Details!
    const filesToggle = screen.getByRole("button", { name: /^Files$/i });
    expect(filesToggle.getAttribute("aria-expanded")).toBe("true");
    await user.click(filesToggle);
    expect(filesToggle.getAttribute("aria-expanded")).toBe("false");

    // Open T-UB412 as the active preview tab in Chat.
    await user.click(
      screen.getByRole("button", {
        name: /Open T-UB412 Fix cache after sign-in/i,
      }),
    );
    await waitFor(() => {
      const tabs = within(chatPanel).getAllByRole("tab");
      expect(tabs).toHaveLength(2);
      expect(tabs[1]?.getAttribute("aria-selected")).toBe("true");
    });

    // 2) Click Open ↗ on T-UB412 -> promotes to Ticket main object with its own tabs and Back button!
    await user.click(
      within(chatPanel).getByRole("button", {
        name: /Open T-UB412 as main view/i,
      }),
    );

    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "ticket:T-UB412",
      );
      expect(
        screen.getByRole("button", { name: /Back to Chats/i }),
      ).toBeTruthy();
    });

    const ticketWorkspace = container.querySelector(".main-object-workspace")!;
    setElementWidth(ticketWorkspace, 1440);

    // Open a tab on the destination Ticket (T-UB413) and mutate T-UB412 status -> source Chat must keep its own tabs & draft!
    await user.click(screen.getByRole("button", { name: /^Details$/i }));
    const ticketScroll = container.querySelector(
      ".detail-scroll",
    ) as HTMLElement;
    ticketScroll.scrollTop = 180;
    fireEvent.scroll(ticketScroll);

    // Collapse `Linked` on Ticket Details before navigating back.
    const relToggle = await screen.findByRole("button", {
      name: /Linked/i,
    });
    expect(relToggle.getAttribute("aria-expanded")).toBe("true");
    await user.click(relToggle);
    expect(relToggle.getAttribute("aria-expanded")).toBe("false");
    // Re-open to click T-UB413, then collapse again.
    await user.click(relToggle);
    await user.click(
      await screen.findByRole("button", {
        name: /T-UB413 · Reset saved filters/i,
      }),
    );
    await user.click(relToggle);
    expect(relToggle.getAttribute("aria-expanded")).toBe("false");

    // 3) Click Back -> restores Chat with its 2 tabs, active tab T-UB412, collapsed Files section, AND unsaved draft!
    await user.click(screen.getByRole("button", { name: /Back to Chats/i }));

    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "chat:chat-1",
      );
    });

    const restoredChatLayout = container.querySelector(".chat-layout")!;
    setElementWidth(restoredChatLayout, 1440);

    await waitFor(() => {
      const restoredPanel = container.querySelector(
        "[data-tabs-panel]",
      ) as HTMLElement;
      expect(restoredPanel).not.toBeNull();
      const restoredTabs = within(restoredPanel).getAllByRole("tab");
      expect(restoredTabs).toHaveLength(2);
      expect(restoredTabs[0]?.textContent).toContain("cache.ts");
      expect(restoredTabs[1]?.textContent).toContain("T-UB412");
      expect(restoredTabs[1]?.getAttribute("aria-selected")).toBe("true");
    });

    // Collapsed `Files` section in Chat Details is restored!
    expect(
      screen
        .getByRole("button", { name: /^Files$/i })
        .getAttribute("aria-expanded"),
    ).toBe("false");
    // Unsaved draft in Chat is preserved!
    expect(draftOf(chatClient, "chat-1").snapshot().text).toBe(
      "Unsaved follow-up thought",
    );

    // 4) Forward (`Alt+→`) returns to T-UB412 with its own tab (T-UB413), scroll position, and collapsed `Linked`!
    fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });

    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "ticket:T-UB412",
      );
    });
    const restoredTicketWs = container.querySelector(".main-object-workspace")!;
    setElementWidth(restoredTicketWs, 1440);

    await waitFor(() => {
      const ticketPanel = container.querySelector(
        "[data-tabs-panel]",
      ) as HTMLElement;
      expect(ticketPanel).not.toBeNull();
      const tabs = within(ticketPanel).getAllByRole("tab");
      expect(tabs).toHaveLength(1);
      expect(tabs[0]?.textContent).toContain("T-UB413");
    });
    expect(
      screen
        .getAllByRole("button", { name: /Linked/i })
        .find((button) => !button.classList.contains("ticket-tab-linked"))
        ?.getAttribute("aria-expanded"),
    ).toBe("false");
    expect(
      (container.querySelector(".detail-scroll") as HTMLElement).scrollTop,
    ).toBe(180);

    // 5) Back (`Alt+←`) returns to Chat again!
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "chat:chat-1",
      );
    });
  });

  test("Chat references from Ticket Details and Markdown ALWAYS open as the main object (never as a tab)", async () => {
    const user = userEvent.setup();
    const chatClient = createTestChatClient();
    const { container } = render(
      <ThreeMainObjectsShell
        initialOwner={{ kind: "ticket", reference: "T-UB412" }}
        chatClient={chatClient}
      />,
    );

    const workspace = container.querySelector(".main-object-workspace")!;
    setElementWidth(workspace, 1440);

    // 1) Click Chat link inside Ticket description Markdown (`ticketd://chat/chat-1`).
    const mdChatLink = await screen.findByRole("button", {
      name: /Sign-in chat/i,
    });
    await user.click(mdChatLink);

    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "chat:chat-1",
      );
    });
    // Tabs panel never opened a Chat tab!
    expect(container.querySelector('[role="tab"]')).toBeNull();

    // Go back to Ticket T-UB412 and click linked Chat inside Ticket Details › Chats.
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "ticket:T-UB412",
      );
    });
    setElementWidth(container.querySelector(".main-object-workspace")!, 1440);

    await user.click(screen.getByRole("button", { name: /^Details$/i }));
    const detailsChatRow = await screen.findByRole("button", {
      name: /Fix the cache after sign-in/i,
    });
    await user.click(detailsChatRow);

    await waitFor(() => {
      expect(screen.getByTestId("active-owner").textContent).toBe(
        "chat:chat-1",
      );
    });
    expect(container.querySelector('[role="tab"]')).toBeNull();
  });
});
