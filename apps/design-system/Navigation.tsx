import { Button } from "@/components/ui/button";
import {
  Sidebar,
  SidebarGroup,
  SidebarHeader,
  SidebarProvider,
  SidebarContent,
  SidebarMenu,
  SidebarMenuItem,
  SidebarMenuButton,
  SidebarTrigger,
  SidebarGroupLabel,
} from "@/components/ui/sidebar";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useLayoutEffect, useRef, useState } from "react";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { Picker } from "@/components/ui/picker";
import { SearchInput } from "@/components/ui/search-input";
import {
  ResizablePanel,
  ResizablePanelGroup,
  ResizableHandle,
} from "@/components/ui/resizable";
import { TicketList } from "@/features/tickets/TicketList";
import { ticketFor } from "@/features/tickets/open-ticket/parts/ticket-fixture";
import { useNarrowPane } from "@/features/tickets/useNarrowPane";
import { RECORD_INSPECTOR_MIN_WIDTH } from "@/features/tabs/tabs-storage";
import { installWidthQueries } from "@/lib/width-queries";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";

const tickets = [
  ticketFor("T-DS13", {
    title: "Publish release notes",
    body: "Describe the changes to the desktop app and link the upgrade guide.",
  }),
  ticketFor("T-DS14", {
    title: "Review release date",
    status: "In progress",
    body: "Confirm the release window with the support team.",
  }),
  ticketFor("T-DS12", {
    title: "Prepare release checklist",
    body: "List the checks required before publishing the desktop build.",
  }),
  ...Array.from({ length: 18 }, (_, i) =>
    ticketFor("T-DS" + (i + 15), {
      title: "Review milestone " + (i + 1),
      status: i % 3 === 0 ? "In progress" : "Todo",
      body: "Review the updated schedule and record any changes.",
    }),
  ),
].map((item) => ({ ...item, project_id: "desktop" }));

function installFixture() {
  mockWindows("main");
  mockIPC((command, payload) => {
    const { reference } = (payload ?? {}) as { reference?: string };
    if (command === "show_ticket")
      return tickets.find((ticket) => ticket.reference === reference);
    return bridgeDefault(command, reference ? { reference } : {});
  });
  const stop = installWidthQueries(document.body);
  return () => {
    stop();
    clearMocks();
  };
}

type View = "list" | "shell" | "detail" | "support" | "bulk";
type Options = { stacked: boolean; view?: View };
const places = ["All tickets", "In progress"] as const;
function Shell({ stacked }: Options) {
  const [active, setActive] = useState<string>(places[0]);
  const [visit, setVisit] = useState<Record<string, number>>({});
  return (
    <SidebarProvider className="h-dvh bg-background">
      <Sidebar closeOnAction collapsible="icon">
        <SidebarHeader>
          <SidebarTrigger className="self-start" />
        </SidebarHeader>
        <SidebarContent>
          <SidebarGroup>
            <SidebarGroupLabel>Workspace</SidebarGroupLabel>
            <nav aria-label="Workspace" className="sidebar-nav">
              <SidebarMenu>
                {places.map((place) => (
                  <SidebarMenuItem key={place}>
                    <SidebarMenuButton
                      isActive={active === place}
                      aria-label={place}
                      tooltip={place}
                      onClick={() =>
                        active === place
                          ? setVisit({
                              ...visit,
                              [place]: (visit[place] ?? 0) + 1,
                            })
                          : setActive(place)
                      }
                    >
                      <DesktopIcon
                        name={place === places[0] ? "Ticket" : "CircleDot"}
                      />
                      <span>{place}</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                ))}
              </SidebarMenu>
            </nav>
          </SidebarGroup>
        </SidebarContent>
      </Sidebar>
      <main className="content-panel">
        {places.map((place) => (
          <div className="h-full" key={place} hidden={place !== active}>
            <Queue
              key={visit[place] ?? 0}
              stacked={stacked}
              view="shell"
              place={place}
            />
          </div>
        ))}
      </main>
    </SidebarProvider>
  );
}

export function Navigation({ stacked, view = "list" }: Options) {
  useLayoutEffect(installFixture, []);
  return (
    <TestReads>
      {view === "shell" ? (
        <Shell stacked={stacked} />
      ) : (
        <div className="h-dvh bg-surface">
          <Queue view={view} stacked={stacked} />
        </div>
      )}
    </TestReads>
  );
}

function Queue({
  stacked,
  view,
  place = "All tickets",
}: Options & { place?: string }) {
  const trigger =
    view === "shell" ? (
      <SidebarTrigger className="md:hidden" aria-label="Navigation" />
    ) : null;
  const [bulk, setBulk] = useState<string[]>(
    view === "bulk" ? ["T-DS13", "T-DS14"] : [],
  );
  const [items, setItems] = useState(tickets);
  const [notice, setNotice] = useState("");
  function finish() {
    setItems(
      items.map((item) =>
        bulk.includes(item.reference) ? { ...item, status: "Done" } : item,
      ),
    );
    setNotice(
      "Marked " +
        bulk.length +
        (bulk.length === 1 ? " ticket" : " tickets") +
        " done",
    );
    setBulk([]);
  }
  function resetSelection() {
    setBulk([]);
    setNotice("");
  }

  const pane = useRef<HTMLDivElement>(null);
  const results = useRef<HTMLElement>(null);
  const detail = useRef<HTMLElement>(null);
  const lastRow = useRef<string | null>(null);
  const scroll = useRef(0);
  const narrow = useNarrowPane(pane, 880);
  const [query, setQuery] = useState("");
  const [status, setStatus] = useState("All");
  const [sort, setSort] = useState("Recent");
  const [selected, setSelected] = useState<string | null>(
    view === "detail" || view === "support" ? "T-DS13" : null,
  );
  const ticket = items.find((item) => item.reference === selected);
  const split = !!ticket && !stacked && !narrow;
  const matches = items.filter(
    (item) =>
      (place === "All tickets" || item.status === place) &&
      (status === "All" || item.status === status) &&
      [item.reference, item.title].some((text) =>
        text.toLowerCase().includes(query.trim().toLowerCase()),
      ),
  );
  if (sort === "Title") matches.sort((a, b) => a.title.localeCompare(b.title));

  function open(reference: string) {
    scroll.current = results.current?.scrollTop ?? 0;
    lastRow.current = reference;
    setSelected(reference);
  }
  function back() {
    lastRow.current = selected;
    if (results.current) scroll.current = results.current.scrollTop;
    setSelected(null);
  }
  useLayoutEffect(() => {
    const list = results.current;
    if (list) list.scrollTop = scroll.current;
    if (selected) {
      if (split && lastRow.current)
        list
          ?.querySelector<HTMLButtonElement>(
            '[data-ticket-reference="' + selected + '"]',
          )
          ?.focus({ preventScroll: true });
      if (!split)
        detail.current
          ?.querySelector<HTMLButtonElement>(
            '[data-slot="return-crumb"] button',
          )
          ?.focus();
    } else if (lastRow.current && list) {
      const row = list.querySelector<HTMLButtonElement>(
        '[data-ticket-reference="' + lastRow.current + '"]',
      );
      (row ?? pane.current?.querySelector("input"))?.focus({
        preventScroll: true,
      });
      lastRow.current = null;
    }
  }, [selected, split]);

  const list = (
    <div className="flex h-full min-h-0 flex-col">
      <PaneHeader leading={trigger} title={place} count={matches.length} />
      <div className="flex flex-wrap items-center gap-2 p-3">
        <SearchInput
          fill
          aria-label="Search tickets"
          placeholder="Search tickets…"
          value={query}
          onValueChange={(value) => {
            setQuery(value);
            resetSelection();
          }}
          count={matches.length}
        />
        {place === "All tickets" && (
          <Picker
            label="Status"
            value={status}
            onValueChange={(value) => {
              setStatus(value);
              resetSelection();
            }}
            options={["All", "Todo", "In progress", "Done"].map((value) => ({
              value,
              label: value,
            }))}
          />
        )}
        <Picker
          label="Sort"
          value={sort}
          onValueChange={setSort}
          options={["Recent", "Title"].map((value) => ({
            value,
            label: value,
          }))}
        />
      </div>
      {bulk.length > 0 ? (
        <div className="flex flex-wrap items-center gap-2 px-3 pb-2">
          <span role="status">{bulk.length} selected</span>
          <Button
            size="sm"
            onClick={() => {
              finish();
              pane.current?.querySelector("input")?.focus();
            }}
          >
            Mark done
          </Button>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              resetSelection();
              pane.current?.querySelector("input")?.focus();
            }}
          >
            Clear
          </Button>
        </div>
      ) : (
        notice && (
          <p className="px-3 pb-2" role="status">
            {notice}
          </p>
        )
      )}
      <section
        ref={results}
        onScroll={(event) => {
          scroll.current = event.currentTarget.scrollTop;
        }}
        aria-label="Matching tickets"
        className="ticket-list q-scroll min-h-0 flex-1 overflow-auto"
      >
        <TicketList
          tickets={matches}
          selected={selected}
          onOpen={open}
          scopeKey={JSON.stringify([status, query])}
          selectable={view !== "shell"}
          bulkSelection={bulk}
          onToggle={(ref) =>
            setBulk(
              bulk.includes(ref)
                ? bulk.filter((item) => item !== ref)
                : [...bulk, ref],
            )
          }
          onSelectMany={(refs) => setBulk([...new Set([...bulk, ...refs])])}
          empty={
            <p role="status" className="p-4">
              No matching tickets
            </p>
          }
          scope={{
            plans: [],
            projects: [{ id: "desktop", name: "Desktop" }],
            showPlan: false,
            showProject: true,
          }}
        />
      </section>
    </div>
  );
  const reader = ticket && (
    <article ref={detail} className="flex h-full min-h-0 flex-col">
      <PaneHeader
        title={ticket.reference}
        leading={
          <>
            {!split && trigger}
            <ReturnCrumb origin={place} onReturn={back} separator={false} />
          </>
        }
      />
      <TicketBody ticket={ticket} />
    </article>
  );
  return (
    <div ref={pane} className="h-full min-h-0">
      {split ? (
        <ResizablePanelGroup
          orientation="horizontal"
          resizeTargetMinimumSize={{ fine: 8, coarse: 44 }}
        >
          <ResizablePanel defaultSize="360px" minSize="300px" maxSize="480px">
            {list}
          </ResizablePanel>
          <ResizableHandle aria-label="Resize ticket list" />
          <ResizablePanel minSize="480px">{reader}</ResizablePanel>
        </ResizablePanelGroup>
      ) : (
        reader || list
      )}
    </div>
  );
}
function TicketBody({ ticket }: { ticket: ReturnType<typeof ticketFor> }) {
  const root = useRef<HTMLDivElement>(null);
  const inline = useNarrowPane(root, RECORD_INSPECTOR_MIN_WIDTH, true);
  return (
    <div
      ref={root}
      className={
        inline ? "q-scroll min-h-0 flex-1 overflow-auto" : "flex min-h-0 flex-1"
      }
    >
      <div
        className={inline ? undefined : "q-scroll min-w-0 flex-1 overflow-auto"}
      >
        <div className="mx-auto max-w-[calc(var(--ticket-prose-measure)+64px)] space-y-4 px-8 py-6 max-sm:px-4">
          <h2 className="text-xl font-semibold">{ticket.title}</h2>
          <p>{ticket.body}</p>
        </div>
      </div>
      <aside
        aria-label="Ticket context"
        className={
          inline
            ? "mx-auto max-w-[calc(var(--ticket-prose-measure)+64px)] space-y-3 border-t px-8 py-6 max-sm:px-4"
            : "q-scroll w-(--record-inspector-width) space-y-3 overflow-auto border-l p-6"
        }
      >
        <h3 className="font-semibold">Ticket context</h3>
        <dl className="space-y-2">
          <dt className="text-sm text-muted-foreground">Status</dt>
          <dd>{ticket.status}</dd>
          <dt className="text-sm text-muted-foreground">Project</dt>
          <dd>Desktop</dd>
        </dl>
      </aside>
    </div>
  );
}
