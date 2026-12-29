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
import { useEffect, useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ChatDetail } from "@/features/chats/ChatDetail";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import type { Document } from "@/features/documents/api";
import { DocumentNavigation } from "@/features/documents/navigation";
import { PlanDetailsSidebar } from "@/features/plans/PlanDetailsSidebar";
import {
  MainObjectDocumentNavigationProvider,
  MainObjectTabsPanel,
  MainObjectTabsProvider,
  createMainObjectDocumentOpener,
  createOwnerTabsRegistry,
  useActiveTabDocumentId,
  useMainObjectPanelState,
  useMainObjectTabStore,
  useMainObjectTabs,
} from "@/features/tabs";
import { DocumentTabStage } from "@/features/tabs/DocumentTabStage";
import { TicketDetails } from "@/features/tickets/TicketDetails";
import { TicketNavigation } from "@/features/tickets/navigation";
import type { Project, Ticket } from "@/lib/api/client";
import type { Plan, View } from "@/lib/api/plans";
import { DraftRecoveryProvider } from "@/lib/draft-recovery";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { TickingChanges } from "@/test/ticking-changes";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

vi.mock("@/lib/sync-review-api", () => ({
  syncReview: {
    conflicts: vi.fn(async () => []),
    versions: vi.fn(async () => []),
    version: vi.fn(),
    restore: vi.fn(),
  },
}));

vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({
    value,
    onChange,
    onPendingChange,
    onEscape,
    autoFocus = false,
    focusRequest = 0,
    label = "Document",
    readOnly = false,
  }: {
    value: string;
    onChange: (value: string) => void;
    onPendingChange?: (pending: boolean) => void;
    onEscape?: () => void;
    autoFocus?: boolean;
    focusRequest?: number;
    label?: string;
    readOnly?: boolean;
  }) => {
    const ref = useRef<HTMLTextAreaElement>(null);
    useEffect(() => {
      if (autoFocus) ref.current?.focus();
    }, [autoFocus]);
    useEffect(() => {
      if (focusRequest > 0) ref.current?.focus();
    }, [focusRequest]);
    return (
      <textarea
        ref={ref}
        aria-label={label}
        data-focus-request={focusRequest}
        readOnly={readOnly}
        value={value}
        onChange={(event) => {
          onPendingChange?.(true);
          onChange(event.target.value);
          onPendingChange?.(false);
        }}
        onKeyDown={(event) => {
          if (event.key === "Escape" && onEscape) {
            event.preventDefault();
            onEscape();
          }
        }}
      />
    );
  },
}));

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

type StoredDraft = {
  owner: string;
  payload: unknown;
  attachments: string[];
  revision: number;
};

type DocumentBridgeState = {
  docs: Map<string, Document>;
  drafts: Map<string, StoredDraft>;
  saveCalls: Array<{
    id: string | null;
    title: string | null;
    body: string | null;
    expectedUpdatedAt: string | null;
    summary?: string | undefined;
  }>;
  conflictOnce: boolean;
  remoteDocOnConflict: Document | null;
  failNextSave: boolean;
};

function createBridgeHarness(initialDocs: Document[]) {
  const state: DocumentBridgeState = {
    docs: new Map(initialDocs.map((doc) => [doc.id, { ...doc }])),
    drafts: new Map(),
    saveCalls: [],
    conflictOnce: false,
    remoteDocOnConflict: null,
    failNextSave: false,
  };

  let saveSeq = 1;

  const install = (
    extra?: (command: string, args?: Record<string, unknown>) => unknown,
  ) => {
    bridge.invoke.mockImplementation(
      async (command: string, rawArgs?: Record<string, unknown>) => {
        const args = rawArgs ?? {};
        if (extra) {
          const handled = extra(command, args);
          if (handled !== undefined) return handled;
        }
        if (command === "draft_retentions") {
          return [...state.drafts.values()].map((entry) => ({
            owner: entry.owner,
            payload: entry.payload,
            attachments: entry.attachments,
            revision: entry.revision,
            updated_at: "2026-12-18T10:00:00Z",
          }));
        }
        if (command === "draft_cutover_pending") return false;
        if (command === "retain_draft") {
          const draft = args.draft as {
            owner: string;
            payload: unknown;
            attachments?: string[];
            revision: number;
          };
          const nextRevision = draft.revision + 1;
          if (draft.payload === null) {
            state.drafts.delete(draft.owner);
          } else {
            state.drafts.set(draft.owner, {
              owner: draft.owner,
              payload: draft.payload,
              attachments: draft.attachments ?? [],
              revision: nextRevision,
            });
          }
          return { ...draft, revision: nextRevision };
        }
        if (command === "release_draft") {
          state.drafts.delete(String(args.owner ?? ""));
          return null;
        }
        if (command === "show_document") {
          const id = String(args.id ?? "");
          const doc = state.docs.get(id);
          if (!doc) throw new Error(`Document ${id} not found`);
          return { ...doc };
        }
        if (command === "document_version") {
          const id = String(args.id ?? "");
          const doc = state.docs.get(id);
          return [
            doc?.updated_at ?? "2026-12-18T10:00:00Z",
            doc?.trashed ?? false,
          ];
        }
        if (command === "document_row") {
          const id = String(args.id ?? "");
          const doc = state.docs.get(id);
          return {
            id,
            heading: doc?.title || doc?.heading || "Document",
            origin_ticket: doc?.origin_ticket ?? null,
            plans: [],
            tickets: [],
            tags: [],
          };
        }
        if (command === "document_context_links") {
          return [[], []];
        }
        if (command === "save_document") {
          const id = (args.id as string | null) ?? `doc-${++saveSeq}`;
          const title = (args.title as string | null) ?? null;
          const body = (args.body as string | null) ?? null;
          const expectedUpdatedAt =
            (args.expectedUpdatedAt as string | null) ?? null;
          const summary = args.summary as string | undefined;
          state.saveCalls.push({
            id,
            title,
            body,
            expectedUpdatedAt,
            summary,
          });

          if (state.failNextSave) {
            state.failNextSave = false;
            throw {
              code: "unavailable",
              message: "Disk busy",
            };
          }

          if (state.conflictOnce) {
            state.conflictOnce = false;
            if (state.remoteDocOnConflict) {
              state.docs.set(id, { ...state.remoteDocOnConflict });
            }
            throw {
              code: "conflict",
              message: "Document changed on another session",
            };
          }

          const existing = state.docs.get(id);
          const nextDoc: Document = {
            id,
            title:
              args.titleChanged || !existing ? title : (existing.title ?? null),
            body: body ?? existing?.body ?? "",
            heading:
              (args.titleChanged ? title : existing?.title) ||
              existing?.heading ||
              "Document",
            summary:
              summary !== undefined ? summary : (existing?.summary ?? null),
            created_at: existing?.created_at ?? "2026-12-18T09:00:00Z",
            updated_at: `2026-12-18T10:0${++saveSeq}:00Z`,
            trashed: existing?.trashed ?? false,
            origin_ticket: existing?.origin_ticket ?? null,
          };
          state.docs.set(id, nextDoc);
          return { ...nextDoc };
        }
        if (command === "resolve_attachment_uri") {
          const uri = String(args.uri ?? "");
          return {
            id: uri.split("/").pop() ?? "att-1",
            display_name: "notes.md",
            original_filename: "notes.md",
            size_bytes: 256,
            kind: "local_snapshot",
            locator: "att-1/notes.md",
          };
        }
        if (command === "attachment_preview") {
          return {
            attachment: {
              id: "att-1",
              display_name: "notes.md",
              original_filename: "notes.md",
              size_bytes: 256,
              kind: "local_snapshot",
              locator: "att-1/notes.md",
            },
            status: "ready",
            kind: "text",
            text: "Preview file body",
          };
        }
        return bridgeDefault(command, args);
      },
    );
  };

  return { state, install };
}

const signInDoc: Document = {
  id: "doc-signin",
  title: "Sign-in checks",
  heading: "Sign-in checks",
  body: "Initial verification checklist.",
  summary: "Account switch checklist",
  created_at: "2026-12-18T09:00:00Z",
  updated_at: "2026-12-18T10:00:00Z",
  trashed: false,
  origin_ticket: "T-UB412",
};

const specDoc: Document = {
  id: "doc-spec",
  title: "Account boundaries",
  heading: "Account boundaries",
  body: "Spec body for account boundaries.",
  summary: null,
  created_at: "2026-12-18T09:00:00Z",
  updated_at: "2026-12-18T10:00:00Z",
  trashed: false,
  origin_ticket: null,
};

const sharedProject: Project = {
  id: "proj-1",
  name: "ticketd",
  path: "/work/ticketd",
  paths: ["/work/ticketd"],
  archived: false,
};

const samplePlan: Plan = {
  id: "plan-1",
  name: "Account switching",
  purpose: "Isolate cached lists across sign-ins",
  archived: false,
};

const sampleTicket: Ticket = {
  id: "ticket-1",
  reference: "T-UB412",
  title: "Clear the ticket list when accounts change",
  body: "See [Sign-in checks](ticketd://document/doc-signin) and [notes.md](ticketd://attachment/att-1).",
  status: "In progress",
  tags: ["ui"],
  project_id: sharedProject.id,
  plan_id: samplePlan.id,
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

function PlanHarness({
  outerOpenDocument,
  outerOpenTicket,
}: {
  outerOpenDocument: (id: string) => void;
  outerOpenTicket: (reference: string) => void;
}) {
  const { registry } = useMainObjectTabs();
  const panel = useMainObjectPanelState(useMainObjectTabs());
  const store = useMainObjectTabStore("plan", samplePlan.id);
  const [expanded, setExpanded] = useState(false);
  const activeDocumentId = useActiveTabDocumentId(store, panel.open);
  const openDoc = createMainObjectDocumentOpener(store, {
    resolveTitle: (id) =>
      id === signInDoc.id
        ? (signInDoc.heading ?? "Sign-in checks")
        : (specDoc.heading ?? "Account boundaries"),
  });

  const planView: View = {
    plan: { ...samplePlan, spec_document_id: specDoc.id },
    documents: [
      {
        id: specDoc.id,
        heading: specDoc.heading ?? "Account boundaries",
        trashed: false,
      },
      {
        id: signInDoc.id,
        heading: signInDoc.heading ?? "Sign-in checks",
        trashed: false,
        origin_ticket: "T-UB412",
      },
    ],
    counts: {
      todo: 1,
      in_progress: 1,
      in_review: 0,
      done: 2,
      canceled: 0,
      duplicate: 0,
    },
    latest_updates: {},
    status_since: {},
    work: null,
    work_summary: null,
    pull_request: null,
    members: [],
  };

  return (
    <DocumentNavigation.Provider value={outerOpenDocument}>
      <TicketNavigation.Provider value={outerOpenTicket}>
        <MainObjectDocumentNavigationProvider
          openDocument={openDoc}
          activeDocumentId={activeDocumentId}
        >
          <div className="main-object-workspace">
            <div className="main-object-main">
              <button
                type="button"
                onClick={() =>
                  store.open({
                    kind: "attachment",
                    title: "notes.md",
                    target: { uri: "ticketd://attachment/att-1" },
                  })
                }
              >
                Preview notes file
              </button>
            </div>
            <aside aria-label="Plan details">
              <PlanDetailsSidebar plan={samplePlan} view={planView} />
            </aside>
            <MainObjectTabsPanel
              owner={{
                kind: "plan",
                id: samplePlan.id,
                label: samplePlan.name,
              }}
              store={store}
              open={panel.open}
              width={panel.width}
              canvasWidth={1360}
              expanded={expanded}
              onWidthChange={registry.setPanelWidth}
              onToggleExpand={() => setExpanded((value) => !value)}
              onRestoreExpanded={() => setExpanded(false)}
              onOpenPanel={() => registry.setPanelOpen(true)}
            />
          </div>
        </MainObjectDocumentNavigationProvider>
      </TicketNavigation.Provider>
    </DocumentNavigation.Provider>
  );
}

beforeEach(() => {
  localStorage.clear();
  resizeListeners.clear();
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("T-UB775: Edit a Document beside the main object", () => {
  test("Chat Details row with source ticket ID opens the Document (not the ticket), highlights its row, shares the file preview slot, and keeps the tab on immediate edit", async () => {
    const harness = createBridgeHarness([signInDoc]);
    harness.install();

    const outerOpenDocument = vi.fn();
    const outerOpenTicket = vi.fn();
    const chat = chatState({
      id: "chat-doc-1",
      title: "Fix account switching",
      links: [
        {
          kind: "document",
          id: signInDoc.id,
          title: "Sign-in checks",
          origin_ticket: "T-UB412",
        },
      ],
    });
    const client = createMockChatClient({
      chats: [
        {
          chat,
          items: [
            {
              kind: "files",
              id: "files-1",
              at: "2026-12-18T10:01:00Z",
              turn_id: "turn-1",
              state: "ended",
              files: [
                {
                  path: "src/cache.ts",
                  open_path: "/work/ticketd/src/cache.ts",
                  kind: "modified",
                  added_lines: 4,
                  removed_lines: 1,
                  confirmed: true,
                },
              ],
            },
          ],
        },
      ],
    });
    vi.spyOn(client, "fileDiff").mockResolvedValue({
      path: "/work/ticketd/src/cache.ts",
      binary: false,
      hunks: [
        {
          old_start: 1,
          old_count: 1,
          new_start: 1,
          new_count: 2,
          lines: [
            { kind: "context", text: "export const cache = new Map();" },
            {
              kind: "add",
              text: "export function clearCache() { cache.clear(); }",
            },
          ],
        },
      ],
    });

    render(
      <TooltipProvider>
        <DraftRecoveryProvider>
          <TickingChanges>
            <TestReads>
              <StatusLineRegion>
                <DocumentNavigation.Provider value={outerOpenDocument}>
                  <TicketNavigation.Provider value={outerOpenTicket}>
                    <MainObjectTabsProvider>
                      <ChatClientContext.Provider value={client}>
                        <ChatProvider>
                          <ChatDetail
                            id="chat-doc-1"
                            visible
                            expanded={false}
                            single={false}
                            onExpand={vi.fn()}
                            onReturn={vi.fn()}
                            onClose={vi.fn()}
                          />
                        </ChatProvider>
                      </ChatClientContext.Provider>
                    </MainObjectTabsProvider>
                  </TicketNavigation.Provider>
                </DocumentNavigation.Provider>
              </StatusLineRegion>
            </TestReads>
          </TickingChanges>
        </DraftRecoveryProvider>
      </TooltipProvider>,
    );

    const layout = document.querySelector(".chat-layout")!;
    setElementWidth(layout, 1440);

    // Open Chat Details column
    const detailsBtn = await screen.findByRole("button", { name: "Details" });
    fireEvent.click(detailsBtn);

    // The Details row displays both the Document title and its source ticket ID ("T-UB412")
    const details = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    const docRow = await within(details).findByRole("button", {
      name: "Open the Document Sign-in checks",
    });
    expect(within(docRow).getByText("T-UB412")).toBeTruthy();

    // Clicking the row opens the Document in the shared preview slot, NOT the source ticket!
    fireEvent.click(docRow);
    expect(outerOpenTicket).not.toHaveBeenCalled();
    expect(outerOpenDocument).not.toHaveBeenCalled();

    // Wait for DocumentTabStage to load and render the 40px sticky reader bar
    const readerBar = await screen.findByText(
      "Initial verification checklist.",
    );
    expect(readerBar).toBeTruthy();
    expect(docRow.getAttribute("aria-current")).toBe("true");
    const docReaderBar = document.querySelector<HTMLElement>(
      "[data-document-reader-bar]",
    )!;
    expect(
      docReaderBar.querySelector(".document-reader-bar-title")?.textContent,
    ).toBe("Document");
    expect(
      within(docReaderBar)
        .getByRole("button", { name: "Document actions" })
        .getAttribute("data-size"),
    ).toBe("icon-compact");

    // Verify NO Open ↗ button exists (Document never takes over as a main object)
    const tabPanel = document.querySelector<HTMLElement>(".tabs-panel")!;
    expect(tabPanel).toBeTruthy();
    expect(
      within(tabPanel).queryByRole("button", { name: /open ↗/i }),
    ).toBeNull();
    const docTab = within(tabPanel).getByRole("tab", {
      name: "Sign-in checks",
    });
    expect(docTab.closest(".tabs-tab")?.hasAttribute("data-preview")).toBe(
      true,
    );

    // Clicking a file in Details replaces the unedited Document in the SAME shared preview slot
    const fileRow = within(details).getByRole("button", { name: /cache\.ts/i });
    fireEvent.click(fileRow);
    expect(
      within(tabPanel).queryByRole("tab", { name: "Sign-in checks" }),
    ).toBeNull();
    expect(
      within(tabPanel).getByRole("tab", { name: /cache\.ts/i }),
    ).toBeTruthy();
    expect(docRow.getAttribute("aria-current")).toBeNull();

    // Reopen the Document into the shared preview slot (replaces cache.ts preview)
    fireEvent.click(docRow);
    expect(
      within(tabPanel).queryByRole("tab", { name: /cache\.ts/i }),
    ).toBeNull();
    await screen.findByText("Initial verification checklist.");
    expect(docRow.getAttribute("aria-current")).toBe("true");

    // Enter Edit mode and type, IMMEDIATELY followed by clicking cache.ts preview!
    fireEvent.click(within(tabPanel).getByRole("button", { name: "Edit" }));
    const editor = await within(tabPanel).findByLabelText("Document");
    fireEvent.change(editor, {
      target: {
        value: "Initial verification checklist.\nVerified second account.",
      },
    });
    // Immediate synchronous click on another preview right after typing
    fireEvent.click(fileRow);

    // Edited Document MUST remain kept (non-preview) in its own tab while cache.ts opens in a fresh preview tab!
    const keptDocTab = within(tabPanel).getByRole("tab", {
      name: "Sign-in checks",
    });
    const newFilePreviewTab = within(tabPanel).getByRole("tab", {
      name: /cache\.ts/i,
    });
    expect(keptDocTab.closest(".tabs-tab")?.hasAttribute("data-preview")).toBe(
      false,
    );
    expect(
      newFilePreviewTab.closest(".tabs-tab")?.hasAttribute("data-preview"),
    ).toBe(true);

    // Switch back to the kept Document tab — typed text is preserved!
    fireEvent.click(keptDocTab);
    expect(
      (within(tabPanel).getByLabelText("Document") as HTMLTextAreaElement)
        .value,
    ).toContain("Verified second account.");
  });

  test("Plan Details row with source ticket ID opens the Document in Plan's preview slot, highlights its row, and shares the slot with file previews", async () => {
    const harness = createBridgeHarness([specDoc, signInDoc]);
    harness.install();

    const outerOpenDocument = vi.fn();
    const outerOpenTicket = vi.fn();
    const registry = createOwnerTabsRegistry();

    render(
      <TooltipProvider>
        <DraftRecoveryProvider>
          <TickingChanges>
            <TestReads>
              <MainObjectTabsProvider registry={registry}>
                <PlanHarness
                  outerOpenDocument={outerOpenDocument}
                  outerOpenTicket={outerOpenTicket}
                />
              </MainObjectTabsProvider>
            </TestReads>
          </TickingChanges>
        </DraftRecoveryProvider>
      </TooltipProvider>,
    );

    // Click the Plan Details row that also displays source ticket ID T-UB412
    const planDetails = screen.getByLabelText("Plan details");
    const docButton = within(planDetails).getByRole("button", {
      name: /Sign-in checks/i,
    });
    expect(within(docButton).getByText("T-UB412")).toBeTruthy();

    fireEvent.click(docButton);
    expect(outerOpenTicket).not.toHaveBeenCalled();
    expect(outerOpenDocument).not.toHaveBeenCalled();

    await screen.findByText("Initial verification checklist.");
    expect(docButton.getAttribute("aria-current")).toBe("true");

    // Double-clicking the preview tab promotes it to kept before another preview opens
    const docTab = screen.getByRole("tab", { name: "Sign-in checks" });
    expect(docTab.closest(".tabs-tab")?.hasAttribute("data-preview")).toBe(
      true,
    );
    fireEvent.doubleClick(docTab);
    expect(docTab.closest(".tabs-tab")?.hasAttribute("data-preview")).toBe(
      false,
    );

    // Opening a file preview now opens in a separate preview tab beside the kept Document
    fireEvent.click(screen.getByRole("button", { name: "Preview notes file" }));
    expect(screen.getByRole("tab", { name: "Sign-in checks" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "notes.md" })).toBeTruthy();
    // Plan Details row no longer highlighted while notes.md is active
    expect(docButton.getAttribute("aria-current")).toBeNull();
  });

  test("Ticket main object opens Document links into the Ticket's shared preview slot without replacing the Ticket", async () => {
    const harness = createBridgeHarness([signInDoc]);
    harness.install((command) => {
      if (command === "show_ticket") return sampleTicket;
      if (command === "ticket_context_links") return [];
      if (command === "ticket_attachments") return [];
      if (command === "ticket_evidence") return [];
      if (command === "ticket_activities") return [];
      if (command === "ticket_chats") return { chats: [] };
      if (command === "ticket_reminder") return null;
      return undefined;
    });

    const outerOpenDocument = vi.fn();
    const registry = createOwnerTabsRegistry();

    render(
      <TooltipProvider>
        <DraftRecoveryProvider>
          <TickingChanges>
            <TestReads>
              <StatusLineRegion>
                <DocumentNavigation.Provider value={outerOpenDocument}>
                  <MainObjectTabsProvider registry={registry}>
                    <TicketDetails
                      selected={sampleTicket.reference}
                      opened={[sampleTicket.reference]}
                      preview={sampleTicket}
                      projects={[sharedProject]}
                      plans={[samplePlan]}
                      expanded
                      mention={null}
                      inboxTarget={null}
                      onMentionReady={vi.fn()}
                      onClearMention={vi.fn()}
                      onExpand={vi.fn()}
                      onReturn={vi.fn()}
                      setSelected={vi.fn()}
                    />
                  </MainObjectTabsProvider>
                </DocumentNavigation.Provider>
              </StatusLineRegion>
            </TestReads>
          </TickingChanges>
        </DraftRecoveryProvider>
      </TooltipProvider>,
    );

    const workspace = document.querySelector(".main-object-workspace")!;
    setElementWidth(workspace, 1440);

    // Click the Document link inside the Ticket description
    const link = await screen.findByRole("button", { name: "Sign-in checks" });
    fireEvent.click(link);

    expect(outerOpenDocument).not.toHaveBeenCalled();
    // Ticket title remains visible as the main object
    expect(
      screen.getByText("Clear the ticket list when accounts change"),
    ).toBeTruthy();
    // Document opens inside the Ticket's Tabs panel
    const tabsPanel = document.querySelector<HTMLElement>(".tabs-panel")!;
    expect(tabsPanel).toBeTruthy();
    await within(tabsPanel).findByText("Initial verification checklist.");
    expect(
      within(tabsPanel).queryByRole("button", { name: /open ↗/i }),
    ).toBeNull();
  });

  test("saving, closing and reopening, and draft recovery work in the narrow Document tab", async () => {
    const harness = createBridgeHarness([signInDoc]);
    harness.install();

    const onKeepPreview = vi.fn();
    const onTitleChange = vi.fn();
    const onUnsavedChange = vi.fn();

    const StageWrapper = ({ show }: { show: boolean }) => (
      <TooltipProvider>
        <DraftRecoveryProvider>
          <TickingChanges>
            <TestReads>
              {show ? (
                <DocumentTabStage
                  documentId={signInDoc.id}
                  title={signInDoc.title ?? "Document"}
                  active
                  preview
                  onKeepPreview={onKeepPreview}
                  onTitleChange={onTitleChange}
                  onUnsavedChange={onUnsavedChange}
                />
              ) : (
                <div>Tab closed</div>
              )}
            </TestReads>
          </TickingChanges>
        </DraftRecoveryProvider>
      </TooltipProvider>
    );

    const { rerender } = render(<StageWrapper show />);
    await screen.findByText("Initial verification checklist.");

    // Edit title and body, click Done to save immediately
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    // Starting to edit keeps the tab, before anything is typed.
    expect(onKeepPreview).toHaveBeenCalledTimes(1);
    const compactToolbar = document.querySelector<HTMLElement>(
      ".document-compact-toolbar",
    )!;
    const compactTitle =
      document.querySelector<HTMLElement>(".document-title")!;
    expect(compactToolbar).toBeTruthy();
    expect(
      compactToolbar.compareDocumentPosition(compactTitle) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Title"), {
      target: { value: "Updated sign-in checks" },
    });
    expect(onKeepPreview).toHaveBeenCalledTimes(1);

    fireEvent.change(screen.getByLabelText("Document"), {
      target: { value: "Saved checklist content." },
    });
    fireEvent.click(screen.getByRole("button", { name: "Done" }));

    await waitFor(() => expect(harness.state.saveCalls).toHaveLength(1));
    await waitFor(() =>
      expect(
        screen.getByRole("status", { name: "Document save status" })
          .textContent,
      ).toBe("Saved"),
    );
    expect(onTitleChange).toHaveBeenLastCalledWith("Updated sign-in checks");

    // Close and reopen: saved content comes back cleanly
    rerender(<StageWrapper show={false} />);
    expect(screen.getByText("Tab closed")).toBeTruthy();

    rerender(<StageWrapper show />);
    await screen.findByText("Saved checklist content.");

    // Now test local draft recovery when a save fails before closing and reopening
    harness.state.failNextSave = true;
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByLabelText("Document"), {
      target: { value: "Unsaved draft to recover" },
    });
    await waitFor(() =>
      expect(
        screen.getByRole("status", { name: "Document save status" })
          .textContent,
      ).toContain("Not saved"),
    );
    // The tab marker is reported by an effect after the status renders.
    await waitFor(() => expect(onUnsavedChange).toHaveBeenLastCalledWith(true));

    // Close and reopen: DraftRecoveryProvider restores the unsaved draft automatically
    rerender(<StageWrapper show={false} />);
    rerender(<StageWrapper show />);
    const recoveredEditor = await screen.findByLabelText("Document");
    expect((recoveredEditor as HTMLTextAreaElement).value).toBe(
      "Unsaved draft to recover",
    );
  });

  test("concurrent-edit conflict shows 'Unsaved draft' and supports both 'Reload saved content' (with Undo) and 'Compare and resolve'", async () => {
    const harness = createBridgeHarness([signInDoc]);
    harness.state.conflictOnce = true;
    harness.state.remoteDocOnConflict = {
      ...signInDoc,
      body: "Remote content from another device.",
      updated_at: "2026-12-18T11:00:00Z",
    };
    harness.install();

    render(
      <TooltipProvider>
        <DraftRecoveryProvider>
          <TickingChanges>
            <TestReads>
              <DocumentTabStage
                documentId={signInDoc.id}
                title={signInDoc.title ?? "Document"}
                active
                preview={false}
                onKeepPreview={vi.fn()}
              />
            </TestReads>
          </TickingChanges>
        </DraftRecoveryProvider>
      </TooltipProvider>,
    );

    await screen.findByText("Initial verification checklist.");
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByLabelText("Document"), {
      target: { value: "Local conflicting draft." },
    });
    fireEvent.click(screen.getByRole("button", { name: "Done" }));

    // Conflict banner and status appear
    await waitFor(() =>
      expect(
        screen.getByRole("status", { name: "Document save status" })
          .textContent,
      ).toBe("Unsaved draft"),
    );
    expect(
      screen.getByRole("button", { name: "Reload saved content" }),
    ).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "Compare and resolve" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Compare your draft with the saved Document",
    });
    expect(dialog.textContent).toContain("Remote content from another device.");
    expect(dialog.textContent).toContain("Local conflicting draft.");
    fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(
        screen.getByRole("status", { name: "Document save status" })
          .textContent,
      ).toBe("Saved"),
    );
    expect(harness.state.docs.get(signInDoc.id)?.body).toBe(
      "Local conflicting draft.",
    );

    // Trigger a second conflict and verify "Reload saved content" + "Undo"
    harness.state.conflictOnce = true;
    harness.state.remoteDocOnConflict = {
      ...harness.state.docs.get(signInDoc.id)!,
      body: "Second remote revision.",
      updated_at: "2026-12-18T12:00:00Z",
    };
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByLabelText("Document"), {
      target: { value: "Another local draft." },
    });
    fireEvent.click(screen.getByRole("button", { name: "Done" }));

    await waitFor(() =>
      expect(
        screen.getByRole("status", { name: "Document save status" })
          .textContent,
      ).toBe("Unsaved draft"),
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Reload saved content" }),
    );
    await screen.findByText("Second remote revision.");
    expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
  });

  test("keyboard editing in the narrow editor: E enters edit mode only when focused inside the tab, Enter moves from title to body, Escape exits back to Edit", async () => {
    const harness = createBridgeHarness([signInDoc]);
    harness.install();

    render(
      <TooltipProvider>
        <DraftRecoveryProvider>
          <TickingChanges>
            <TestReads>
              <div>
                <button type="button">Outside main control</button>
                <DocumentTabStage
                  documentId={signInDoc.id}
                  title={signInDoc.title ?? "Document"}
                  active
                  preview
                  onKeepPreview={vi.fn()}
                />
              </div>
            </TestReads>
          </TickingChanges>
        </DraftRecoveryProvider>
      </TooltipProvider>,
    );

    await screen.findByText("Initial verification checklist.");

    // Pressing E outside the Document tab must NOT hijack focus into the Document editor
    const outsideButton = screen.getByRole("button", {
      name: "Outside main control",
    });
    outsideButton.focus();
    fireEvent.keyDown(outsideButton, { key: "e" });
    expect(screen.queryByLabelText("Document")).toBeNull();

    // Focusing inside the Document tab and pressing E enters edit mode
    const editBtn = screen.getByRole("button", { name: "Edit" });
    editBtn.focus();
    fireEvent.keyDown(editBtn, { key: "e" });
    const bodyInput = await screen.findByLabelText("Document");
    expect(bodyInput).toBeTruthy();

    // Enter in Title moves focus to body editor
    const titleInput = screen.getByLabelText("Title");
    titleInput.focus();
    fireEvent.keyDown(titleInput, { key: "Enter" });
    await waitFor(() => expect(document.activeElement).toBe(bodyInput));

    // Escape exits edit mode and restores focus to Edit button
    fireEvent.keyDown(bodyInput, { key: "Escape" });
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Edit" })).toBeTruthy(),
    );
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Edit" }),
    );
  });
});
