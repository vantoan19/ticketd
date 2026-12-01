import { tagVocabularyForCollection } from "@/lib/api/ticket-tag-groups";
import { getGithubIntegration } from "@/lib/api/github";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useSourceConnectionRefresh } from "./useSourceConnectionRefresh";
import { useTicketBoard } from "./useTicketBoard";
import { useBoardStatus } from "./useBoardStatus";
import {
  client,
  type FindFilter,
  type Project,
  type SourceCounts,
  type StatusCounts,
  type Ticket,
  type TicketTagGroupFilter,
} from "@/lib/api/client";
import {
  sourcesClient,
  type RefreshReport,
  type SourceEntry,
  type SourceHealth,
} from "@/lib/api/sources";
import { statusCountKey, ticketStatuses } from "@/lib/statuses";
import { loadPreferences, usePreferences } from "@/lib/preferences";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  useOnWorkspaceChange,
  useWorkspaceChange,
} from "@/lib/workspace-change";
import {
  read,
  ticketTagVocabularyRead,
  updateRead,
  useRead,
  useWrote,
} from "@/lib/workspace-reads";
import type { MentionTarget } from "./Backlinks";
import type { PlaceStore } from "@/app/navigation";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  ticketScopeKey,
  ticketScopeOf,
  type PlanViewMode,
  type TicketsPlace,
} from "./tickets-place";
export const PAGE_SIZE = 50;

/**
 * Reads the first `pages` pages of a result, PAGE_SIZE at a time (the core
 * caps one read at 100), stopping at a short page.
 */
async function readPages(filter: FindFilter, pages: number) {
  const tickets: Ticket[] = [];
  for (let page = 0; page < pages; page++) {
    const chunk = await client.findTickets({
      ...filter,
      offset: page * PAGE_SIZE,
      limit: PAGE_SIZE,
    });
    tickets.push(...chunk);
    if (chunk.length < PAGE_SIZE) break;
  }
  // A ticket that moved between reads is listed once.
  return [...new Map(tickets.map((ticket) => [ticket.id, ticket])).values()];
}
const sourceCatalogRead = read({
  key: "source-catalog",
  call: sourcesClient.list,
  failure: "load ticket sources",
});
const githubIntegrationRead = read({
  key: "github-integration",
  call: getGithubIntegration,
  failure: "load GitHub settings",
});
const EMPTY_SOURCES: SourceEntry[] = [];

type RefreshOptions = { reportFailure?: boolean };
type View = "tickets" | "projects" | "plans" | "settings" | "inbox";
/**
 * A mention being followed. It is not `ready` until the selected ticket's record
 * has been read after the mention was followed (or that read failed), so it is
 * judged against the stored text rather than a copy a change has made stale or
 * a failure has left behind.
 */
export type FollowedMention = MentionTarget & { key: number; ready: boolean };
export type TicketWorkspace = ReturnType<typeof useTicketWorkspace>;
export type TicketListPosition = {
  index: number;
  total: number;
  statusGroup?: { index: number; total: number; status: string };
};
export function markReady(
  mention: FollowedMention | null,
  reference: string | null,
): FollowedMention | null {
  return mention && !mention.ready && mention.reference === reference
    ? { ...mention, ready: true }
    : mention;
}

/**
 * The ticket scopes keep their places (filters, open ticket, list scroll) in
 * `memory.places` for the session. `memory.active` says the workspace is the
 * screen shown, as it is not while the Inbox or another view is.
 */
export function useTicketWorkspace(
  setView: (view: View, options?: { key?: string }) => void,
  setCreating: (value: boolean) => void,
  memory?: {
    places: PlaceStore;
    active: boolean;
    /** A ticket opened from a link, a chip or beside its origin: a history step. */
    onOpen?: (reference: string, scopeKey: string) => void;
  },
) {
  const places = memory?.places;
  const active = memory?.active ?? true;
  const { ticketLayout } = usePreferences();
  const [projects, setProjects] = useState<Project[]>([]);
  const [plans, setPlans] = useState<
    { id: string; name: string; archived: boolean; purpose: string }[]
  >([]);
  const [filter, setFilter] = useState("all");
  const [navigation, setNavigation] = useState<{
    kind: "all" | "ready" | "progress" | "trash";
    project: string;
    plan: string;
  }>({ kind: "all", project: "all", plan: "" });
  const [queryError, setQueryError] = useState(false);
  // A failed refresh after a list was shown keeps that list rather than blanking it.
  const [refreshFailed, setRefreshFailed] = useState(false);
  const listLoaded = useRef(false);
  const [listKnown, setListKnown] = useState(false);
  const [plansKnown, setPlansKnown] = useState(false);
  const [plansFailure, setPlansFailure] = useState<FailureDescription | null>(
    null,
  );
  const plansGeneration = useRef(0);
  const refreshPlans = useCallback(async () => {
    const request = ++plansGeneration.current;
    try {
      const items = await client.listPlans();
      if (request !== plansGeneration.current) return;
      setPlans(items);
      setPlansKnown(true);
      setPlansFailure(null);
    } catch (reason) {
      if (request === plansGeneration.current)
        setPlansFailure(describeFailure(reason, "load Plans"));
    }
  }, []);
  const lastSnapshot = useRef("");
  const [query, setQuery] = useState("");
  // How many pages of PAGE_SIZE the list shows: "Show 50 more" adds one
  // (P17); every change of scope, search or filter starts again at one.
  const [pages, setPages] = useState(1);
  const resetPaging = useCallback(() => setPages(1), []);
  const [plan, setPlan] = useState("");
  const [status, setStatus] = useState("");
  const [tags, setTags] = useState("");
  const [groupChoices, setTagGroups] = useState<TicketTagGroupFilter[]>([]);
  const sharedVocabulary = useRead(ticketTagVocabularyRead, null).value;
  const tagVocabulary = useMemo(
    () => tagVocabularyForCollection(sharedVocabulary, "tickets"),
    [sharedVocabulary],
  );
  const tagGroups = useMemo(() => {
    if (!tagVocabulary || !groupChoices.length) return groupChoices;
    // A workspace edit can remove a group or move one of its choices.
    return groupChoices.flatMap((choice) => {
      if (!tagVocabulary.groups.some(({ id }) => id === choice.group_id))
        return [];
      const ids = choice.tag_ids.filter((id) =>
        tagVocabulary.tags.some(
          (tag) => tag.id === id && tag.group_id === choice.group_id,
        ),
      );
      return ids.length || choice.include_empty
        ? [{ ...choice, tag_ids: ids }]
        : [];
    });
  }, [groupChoices, tagVocabulary]);
  const [availability, setAvailability] = useState("");
  const [family, setFamily] = useState("");
  // "all", "local", or a provider id such as "github".
  const [source, setSourceFilter] = useState("all");
  // The connectors and what is saved for each. The source filter appears once one is saved.
  const sourceCatalog = useRead(sourceCatalogRead, undefined);
  const githubCatalog = useRead(githubIntegrationRead, undefined);
  const sourceEntries = sourceCatalog.value ?? EMPTY_SOURCES;
  const githubIntegration = githubCatalog.value ?? null;
  const retryCatalog = sourceCatalog.retry;
  const retryGithub = githubCatalog.retry;
  const readSourceEntries = useCallback(() => {
    void Promise.all([retryCatalog(), retryGithub()]);
  }, [retryCatalog, retryGithub]);
  const configuredSources = [
    ...new Set(
      sourceEntries
        .filter((entry) => entry.saved)
        .map((entry) => entry.connector.provider)
        .concat(githubIntegration?.repositories.length ? ["github"] : []),
    ),
  ];
  const [sourceCounts, setSourceCounts] = useState<SourceCounts | null>(null);
  // What the core persisted about each source's freshness, and whether a refresh
  // (startup, periodic or explicit) is running. Kept when a read fails, so a
  // transient error never blanks the sync popup or claims a refresh succeeded.
  const [
    {
      health: sourceHealth,
      verifiedCredentials,
      failure: sourceHealthReadFailure,
    },
    setSourceHealthState,
  ] = useState<{
    health: SourceHealth;
    verifiedCredentials: ReadonlyMap<string, { account: string; read: number }>;
    failure: number;
  }>({
    health: { refreshing: false, sources: [] },
    verifiedCredentials: new Map(),
    failure: 0,
  });
  const healthRead = useRef(0);
  const [sourceRefresh, setSourceRefresh] = useState<{
    running: boolean;
    report: RefreshReport | null;
    error: string;
    errorAt: string | null;
  }>({ running: false, report: null, error: "", errorAt: null });
  const [trash, setTrash] = useState(false);
  const [tickets, setTickets] = useState<Ticket[]>([]);
  // The counts describe the whole filtered result; they are null in Trash,
  // which lists tickets flat.
  const [counts, setCounts] = useState<StatusCounts | null>(null);
  // How many tickets the scope holds without search or filters; null while
  // nothing is narrowing it.
  const [scopeTotal, setScopeTotal] = useState<number | null>(null);
  // Next past the last shown ticket loads more and then opens the one after.
  const [pendingNext, setPendingNext] = useState<number | null>(null);
  const [selected, selectTicket] = useState<string | null>(null);
  // The open ticket takes the full width rather than sitting beside the list.
  const [expanded, setExpanded] = useState(false);
  // The view of the Plan on screen; other scopes ignore it.
  const [planView, setPlanView] = useState<PlanViewMode>("overview");
  const [mention, setMention] = useState<FollowedMention | null>(null);
  // The ticket a jump asked the list to scroll to, until its row is in view.
  const [reveal, setReveal] = useState<string | null>(null);
  const clearReveal = useCallback(() => setReveal(null), []);
  // The Tickets opened in this session, least recently selected first. The
  // most recent keep their pages mounted (hidden unless selected); see TicketDetails.
  const [opened, setOpened] = useState<string[]>([]);
  // Every selection ends the previous mention; following a backlink starts one.
  const setSelected = useCallback(
    (reference: string | null, target?: MentionTarget) => {
      selectTicket(reference);
      setReveal((asked) => (asked === reference ? asked : null));
      if (reference)
        setOpened((items) =>
          items.at(-1) === reference
            ? items
            : [...items.filter((item) => item !== reference), reference],
        );
      setMention(target ? { ...target, key: Date.now(), ready: false } : null);
    },
    [],
  );
  const clearMention = useCallback(() => setMention(null), []);
  // The list's scroll for the scope on screen. `settling` holds it while a new
  // scope's list loads (`loadStarted` once that read has begun), so the scrolling
  // that load causes is not remembered.
  const scrolled = useRef(0);
  // Counts every recall and scope change, so that a recalled ticket's check can
  // tell whether it still owns the selection when it answers.
  const recall = useRef(0);
  const settling = useRef(false);
  const loadStarted = useRef(false);
  const scopeKey = ticketScopeKey(navigation);
  // The place is written as the person works, while the workspace is on screen.
  // Leaving to the Inbox clears the open ticket without touching the place.
  useEffect(() => {
    if (!active) return;
    places?.remember("tickets", scopeKey, {
      filters: {
        query,
        plan,
        status,
        availability,
        tags,
        tagGroups: groupChoices,
        family,
        source,
      },
      selected,
      expanded,
      scroll: scrolled.current,
      planView,
    });
  }, [
    active,
    places,
    scopeKey,
    query,
    plan,
    status,
    availability,
    tags,
    groupChoices,
    family,
    source,
    selected,
    expanded,
    planView,
  ]);
  /** Remember where the list is scrolled. */
  function rememberScroll(top: number) {
    if (settling.current) return;
    scrolled.current = top;
    const place = places?.recall("tickets", scopeKey);
    if (place) places?.remember("tickets", scopeKey, { ...place, scroll: top });
  }
  /**
   * Where to scroll the list now, or null while a new scope's list is still
   * loading. Call it each time the workspace is shown or its loading changes.
   */
  /** How far the scope on screen is scrolled, or was when it was left. */
  const scrollTop = useCallback(() => scrolled.current, []);
  const settleScroll = useCallback((loadingNow: boolean) => {
    if (settling.current) {
      if (loadingNow) loadStarted.current = true;
      if (loadingNow || !loadStarted.current) return null;
      settling.current = false;
      loadStarted.current = false;
    }
    return scrolled.current;
  }, []);
  // A remembered ticket that was deleted, or trashed or restored, since it was
  // left drops out without a word.
  // Only a ticket the core says is missing, or is in the other Trash state, is
  // gone. A read that failed says nothing, so it keeps the selection.
  function resolveSelected(reference: string, trashed: boolean) {
    const mine = ++recall.current;
    void client
      .showTicket(reference)
      .then(
        (ticket) => ticket.trashed === trashed,
        (reason: unknown) => toFailure(reason).code !== "not_found",
      )
      .then((found) => {
        if (!found && mine === recall.current)
          selectTicket((open) => (open === reference ? null : open));
      });
  }
  /** Reopen the ticket this scope had open, as the Inbox gave up its own. */
  function recallOpenTicket() {
    const place = places?.recall("tickets", scopeKey);
    setSelected(place?.selected ?? null);
    setExpanded(place?.expanded ?? false);
    if (place?.selected) resolveSelected(place.selected, trash);
  }
  const markMentionReady = useCallback(
    (reference: string) =>
      setMention((current) => markReady(current, reference)),
    [],
  );
  const clearOpened = useCallback(() => {
    setOpened([]);
  }, []);
  const wrote = useWrote();
  // A local preference (sidebar, display) that could not be saved. It stays
  // until dismissed: a later list load has nothing to do with it.
  const [error, setError] = useState("");
  // Why the list could not load, for the list's own failure state. Nothing is
  // reported window-wide: the pane that failed says so.
  const [listFailure, setListFailure] = useState<FailureDescription | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [listRevision, setRevision] = useState(0);
  // The list only changes when a listed ticket does, but a Document, Activity or
  // another ticket can change what the open ticket's page shows. Pages key their
  // reads on this revision, so it also moves with every workspace change.
  const workspaceChange = useWorkspaceChange();
  const revision = listRevision + workspaceChange;
  // Advances on every successful poll, changed data or not, for views that poll their own sources.
  const [pollTick, setPollTick] = useState(0);
  const generation = useRef(0);
  // A click that must explain a failed reload sets this to the generation it
  // was made at. Any list read started after it explains its failure, and the
  // first of them to settle ends it: reads already in flight, which the click's
  // own reload replaces, neither explain nor end it.
  const explainAfter = useRef<number | null>(null);
  // Only the scope's own fields matter to a fetch; depending on the object would
  // refetch whenever the same scope is chosen again.
  const scopeKind = navigation.kind;
  const scopePlan = navigation.plan;
  const layout = !trash ? ticketLayout : "list";
  const tagDefinitions = tags ? tagVocabulary?.tags : undefined;
  const tagFilters = useMemo(() => {
    const names = tags
      .split(",")
      .map((tag) => tag.trim())
      .filter(Boolean);
    const tagIds: string[] = [];
    const unmatchedNames: string[] = [];
    for (const name of names) {
      const id = tagDefinitions?.find((tag) => tag.name === name)?.id;
      if (id) tagIds.push(id);
      else unmatchedNames.push(name);
    }
    return {
      tags: unmatchedNames,
      ...(tagIds.length > 0 && { tag_ids: tagIds }),
      ...(tagGroups.length > 0 && { tag_groups: tagGroups }),
    };
  }, [tags, tagGroups, tagDefinitions]);
  const filterArgs = useMemo<FindFilter>(
    () => ({
      query,
      project: filter === "all" || filter === "unlinked" ? null : filter,
      unlinked: filter === "unlinked",
      plan: plan || null,
      status: status || null,
      ...tagFilters,
      availability: availability || null,
      family: family || null,
      source:
        source === "all"
          ? null
          : source === "local"
            ? "Local"
            : { Provider: source },
      order: query ? "Newest" : "Workflow",
      limit: PAGE_SIZE,
      offset: 0,
    }),
    [query, filter, plan, status, tagFilters, availability, family, source],
  );
  const board = useTicketBoard(filterArgs, layout === "board", workspaceChange);
  const refreshBoard = board.refresh;
  const takeExplanation = useCallback((request: number) => {
    const explain =
      explainAfter.current !== null && request > explainAfter.current;
    if (explain) explainAfter.current = null;
    return explain;
  }, []);
  const refresh = useCallback(
    async (options?: RefreshOptions) => {
      const request = ++generation.current;
      void refreshPlans();
      let timeout = 0;
      try {
        // A search lists newest first, like Trash; every other list is grouped by
        // status, so it pages through workflow order.
        // What the scope alone would list, so a filtered list can say "N of M".
        const unfiltered: FindFilter = {
          ...filterArgs,
          query: "",
          plan: scopePlan || null,
          status: scopeKind === "progress" ? "In progress" : null,
          tags: [],
          ...(filterArgs.tag_ids && { tag_ids: [] }),
          ...(filterArgs.tag_groups && { tag_groups: [] }),
          availability: scopeKind === "ready" ? "Ready" : null,
          family: null,
          order: "Workflow",
        };
        const scoped =
          JSON.stringify({ ...unfiltered, order: 0 }) ===
          JSON.stringify({ ...filterArgs, order: 0 });
        const result = await Promise.race([
          Promise.all([
            trash ? client.listTrash() : readPages(filterArgs, pages),
            client.listProjects(),
            trash ? Promise.resolve(null) : client.countTickets(filterArgs),
            // Source counts only decorate the filter, so they never fail the list.
            trash
              ? Promise.resolve(null)
              : client.countBySource(filterArgs).catch(() => null),
            trash || scoped
              ? Promise.resolve(null)
              : client.countTickets(unfiltered).catch(() => null),
            layout === "board" ? refreshBoard() : Promise.resolve(),
          ]),
          new Promise<never>((_, reject) => {
            timeout = window.setTimeout(
              () => reject(new Error("Timed out")),
              5000,
            );
          }),
        ]);
        if (request !== generation.current) return;
        takeExplanation(request);
        listLoaded.current = true;
        setListKnown(true);
        setPollTick((value) => value + 1);
        setQueryError(false);
        setRefreshFailed(false);
        setListFailure(null);
        // The same data again changes nothing, so views are not told to reload.
        const snapshot = JSON.stringify([trash, pages, result]);
        if (snapshot === lastSnapshot.current) return;
        lastSnapshot.current = snapshot;
        setTickets(result[0]);
        setCounts(result[2]);
        setSourceCounts(result[3]);
        setScopeTotal(result[4]?.total ?? null);
        setProjects(result[1]);
        setRevision((value) => value + 1);
      } catch (reason) {
        if (request !== generation.current) return;
        const explain = takeExplanation(request);
        lastSnapshot.current = "";
        if (listLoaded.current) setRefreshFailed(true);
        else setQueryError(true);
        // Polling keeps the saved list quiet; an explicit retry explains its failure.
        if (!listLoaded.current || options?.reportFailure || explain)
          setListFailure(describeFailure(reason, "load tickets"));
      } finally {
        window.clearTimeout(timeout);
        if (request === generation.current) setLoading(false);
      }
    },
    [
      trash,
      pages,
      scopeKind,
      scopePlan,
      filterArgs,
      layout,
      refreshBoard,
      refreshPlans,
      takeExplanation,
    ],
  );
  // A write can finish after navigation, including when its view has unmounted.
  const currentRefresh = useRef(refresh);
  useLayoutEffect(() => {
    currentRefresh.current = refresh;
  }, [refresh]);
  const refreshCurrentScope = useCallback(() => currentRefresh.current(), []);
  const readSourceHealth = useCallback(
    (verified?: { connection: string; account: string }) => {
      const request = ++healthRead.current;
      if (verified)
        setSourceHealthState((state) => ({
          ...state,
          verifiedCredentials: new Map(state.verifiedCredentials).set(
            verified.connection,
            { account: verified.account, read: request },
          ),
        }));
      void sourcesClient.health().then(
        (health) => {
          if (request === healthRead.current)
            setSourceHealthState((state) => ({
              health,
              verifiedCredentials: new Map(
                [...state.verifiedCredentials].filter(
                  ([, evidence]) => evidence.read > request,
                ),
              ),
              failure: 0,
            }));
        },
        () => {
          if (request === healthRead.current)
            setSourceHealthState((state) => ({ ...state, failure: request }));
        },
      );
    },
    [],
  );
  const connectionRefreshes = useSourceConnectionRefresh(
    sourceHealth.sources,
    readSourceHealth,
  );
  useEffect(() => {
    void readSourceHealth();
    return () => {
      healthRead.current += 1;
    };
  }, [pollTick, readSourceHealth]);
  useEffect(() => {
    const generationRef = generation;
    const timer = window.setTimeout(() => {
      setLoading(true);
      void refresh();
    }, 0);
    return () => {
      window.clearTimeout(timer);
      generationRef.current++;
    };
  }, [refresh]);
  // Changes from anywhere (the CLI, an agent, another window) refetch the list
  // quietly; an unchanged workspace costs nothing here.
  useOnWorkspaceChange(() => void refresh());
  async function sourceConnectionsChanged(added?: SourceEntry) {
    const id = added?.saved?.id;
    if (!added || !id) {
      await wrote();
      return;
    }
    // Show the saved connection immediately, including when the next read fails.
    await wrote({
      fills: [
        updateRead(
          sourceCatalogRead,
          undefined,
          (current) => [
            ...current.filter(
              ({ connector, saved }) =>
                connector.provider !== added.connector.provider ||
                (saved && saved.id !== id),
            ),
            added,
          ],
          EMPTY_SOURCES,
        ),
      ],
    });
  }
  // Next past the last shown ticket opens the next one once it has loaded.
  if (pendingNext !== null && tickets.length > pendingNext) {
    const target = tickets[pendingNext];
    setPendingNext(null);
    if (target) setSelected(target.reference);
  }
  /**
   * Imports matching issues and refreshes tracked tickets now, optionally only
   * one. Saved content stays visible while it runs and when it fails.
   */
  async function refreshSources(ticket?: string) {
    setSourceRefresh({ running: true, report: null, error: "", errorAt: null });
    try {
      const report = await sourcesClient.refresh(ticket);
      setSourceRefresh({ running: false, report, error: "", errorAt: null });
    } catch (reason) {
      setSourceRefresh({
        running: false,
        report: null,
        error: describeFailure(reason, "refresh").sentence,
        errorAt: new Date().toISOString(),
      });
    }
    // Every run writes (the sources' health, and each confirmed Ticket's
    // refresh time), even a failed one or one that imported nothing. Its write
    // report catches the token up, so the poll starts no second wave, and moves
    // the shared version, which reloads the list once. That reload explains its
    // failure.
    explainAfter.current = generation.current;
    await wrote();
  }
  function setSource(next: string) {
    setSourceFilter(next);
    setPages(1);
  }
  async function create(
    title: string,
    body: string,
    status: string,
    project: string | null,
    planId: string | null,
    tags: string[],
    keepOpen = false,
    requestId?: string,
    followCreated?: boolean,
    blockers: string[] = [],
  ) {
    const ticket = await client.createTicket(
      title,
      body,
      status,
      project,
      planId,
      tags,
      followCreated ?? loadPreferences().followCreated,
      requestId,
      blockers,
    );
    // The new Ticket is known at once; reads catch up behind it.
    const reported = wrote({ ticket });
    if (!keepOpen) {
      setCreating(false);
      setSelected(ticket.reference);
    }
    // The report moves the shared version, which reloads the list.
    await reported;
    return ticket.reference;
  }
  // A committed archive changes the catalog even if the next list read fails.
  const patchProject = useCallback((updated: Project) => {
    generation.current += 1;
    lastSnapshot.current = "";
    setProjects((items) =>
      items.map((item) => (item.id === updated.id ? updated : item)),
    );
  }, []);
  // Shows a Ticket a write returned in the list at once (the Ticket list is not
  // on the reads module yet) and drops a list read sent before the write.
  const patchTicket = useCallback((updated: Ticket) => {
    generation.current++;
    setTickets((items) =>
      items.map((item) => {
        if (item.id !== updated.id) return item;
        // Detail mutations return a Ticket without the page-only summary.
        // Retain it while it still identifies the same latest Activity.
        return item.progress_summary !== undefined &&
          item.progress_summary?.activity_id ===
            updated.latest_update?.activity_id
          ? { ...updated, progress_summary: item.progress_summary }
          : updated;
      }),
    );
  }, []);
  // The write report for the workspace's own writes (see `useTicketChanged`).
  const changed = useCallback(
    (updated: Ticket) => {
      patchTicket(updated);
      return wrote({ ticket: updated });
    },
    [patchTicket, wrote],
  );
  const statusAction = useBoardStatus({
    board,
    refresh,
    patchTicket,
    changed,
  });
  const total = counts ? counts.total : tickets.length;
  const selectedIndex = tickets.findIndex(
    (item) => item.reference === selected,
  );
  /** The selected ticket's place in the whole result. */
  const selectedStatus = tickets[selectedIndex]?.status;
  let position: TicketListPosition | null = null;
  if (selectedStatus) {
    const group = tickets.filter(({ status }) => status === selectedStatus);
    const knownStatus = ticketStatuses.find(
      (status) => status === selectedStatus,
    );
    const groupCount =
      counts && knownStatus ? counts[statusCountKey[knownStatus]] : 0;
    position = {
      index: selectedIndex + 1,
      total,
      statusGroup: {
        status: selectedStatus,
        index: group.findIndex(({ reference }) => reference === selected) + 1,
        // Counts include later pages. A just-saved status can move the row
        // before those counts refresh, so the loaded group is the minimum.
        total: Math.max(group.length, groupCount),
      },
    };
  }
  function openAdjacent(direction: 1 | -1) {
    if (selectedIndex < 0) return;
    const next = tickets[selectedIndex + direction];
    if (next) {
      setSelected(next.reference);
    } else if (direction === 1 && tickets.length < total) {
      // The position stays put (and Next keeps focus) while more load.
      setPendingNext(selectedIndex + 1);
      setPages((value) => value + 1);
    }
  }
  // A decision needs the queue before the write can remove its row from the
  // results. Read beyond the loaded page only when the review count requires it.
  async function readReviewQueue(fresh = false) {
    if (trash || (filterArgs.status && filterArgs.status !== "In review"))
      return [];
    const reviewFilter = { ...filterArgs, status: "In review" };
    if (fresh) {
      const { total } = await client.countTickets(reviewFilter);
      return readPages(reviewFilter, Math.ceil(total / PAGE_SIZE));
    }
    const column = board.columns.find(({ status }) => status === "In review");
    const loaded =
      layout === "board"
        ? (column?.tickets ?? [])
        : tickets.filter(({ status }) => status === "In review");
    const reviewCount = layout === "board" ? column?.total : counts?.in_review;
    if (reviewCount == null || loaded.length >= reviewCount) return loaded;
    return readPages(reviewFilter, Math.ceil(reviewCount / PAGE_SIZE));
  }
  /** Every reference the current search and filters match, across pages. */
  async function matchingReferences(): Promise<string[]> {
    const found = await readPages(
      filterArgs,
      Math.max(1, Math.ceil(total / PAGE_SIZE)),
    );
    return found.map((ticket) => ticket.reference);
  }
  const scopeName =
    navigation.kind === "trash"
      ? "Trash"
      : navigation.project === "unlinked"
        ? "No project"
        : navigation.project !== "all"
          ? (projects.find((p) => p.id === navigation.project)?.name ??
            "Project")
          : navigation.plan
            ? (plans.find((e) => e.id === navigation.plan)?.name ?? "Plan")
            : navigation.kind === "ready"
              ? "Ready"
              : navigation.kind === "progress"
                ? "In progress"
                : "All tickets";
  /**
   * Clears the filter dimensions back to the view's own scope. The search and
   * the source tabs are not filters: each clears with its own control (list
   * F-09).
   */
  function clearFilters() {
    setPlan(navigation.plan);
    setStatus(navigation.kind === "progress" ? "In progress" : "");
    setAvailability(navigation.kind === "ready" ? "Ready" : "");
    setTags("");
    setTagGroups([]);
    setFamily("");
    setPages(1);
  }
  function scope(
    next: "all" | "ready" | "progress" | "trash",
    project = "all",
    planId = "",
  ) {
    setView("tickets", { key: showScope(next, project, planId) });
  }
  /** Show a scope as it was left, and return its key; the caller adds the step. */
  function showScope(
    next: "all" | "ready" | "progress" | "trash",
    project: string,
    planId: string,
  ): string {
    // Choosing the scope already on screen starts it afresh; coming back to a
    // scope shows it as it was left. Checks of earlier recalls no longer apply.
    recall.current++;
    const key = ticketScopeKey({ kind: next, project, plan: planId });
    const place =
      key === scopeKey && active ? undefined : places?.recall("tickets", key);
    const filters: TicketsPlace["filters"] = place?.filters ?? {
      query: "",
      plan: planId,
      status: next === "progress" ? "In progress" : "",
      availability: next === "ready" ? "Ready" : "",
      tags: "",
      tagGroups: [],
      family: "",
      source: "all",
    };
    // Trash lists only trashed tickets; an open ticket from another scope would
    // sit beside it as "outside the current results", so entering or leaving
    // Trash starts without a selection.
    if ((next === "trash") !== trash) selectTicket(null);
    // A new scope opens on its own list, not on a ticket left over from the
    // previous one (it would sit full-width as "outside the current results").
    if (
      next !== navigation.kind ||
      project !== navigation.project ||
      planId !== navigation.plan
    )
      setSelected(null);
    setNavigation({ kind: next, project, plan: planId });
    setPlanView(place?.planView ?? "overview");
    setTrash(next === "trash");
    setFilter(project);
    setPlan(filters.plan);
    setStatus(filters.status);
    setAvailability(filters.availability);
    setTags(filters.tags);
    setTagGroups(filters.tagGroups);
    setFamily(filters.family);
    setSourceFilter(filters.source);
    setQuery(filters.query);
    setPages(1);
    if (place) {
      setSelected(place.selected);
      setExpanded(place.expanded);
      if (place.selected) resolveSelected(place.selected, next === "trash");
    }
    if (key !== scopeKey || !active) scrolled.current = place?.scroll ?? 0;
    if (key !== scopeKey) {
      settling.current = true;
      loadStarted.current = false;
    }
    return key;
  }
  /**
   * A palette jump: show the ticket where it lives, on its row. That is Trash
   * for a trashed ticket and otherwise All tickets, whose remembered filters are
   * cleared when any is on, since one could hide the ticket. Returns the scope's
   * key; the caller adds the history step.
   */
  function jump(reference: string, trashed: boolean): string {
    const key = showScope(trashed ? "trash" : "all", "all", "");
    const filters = places?.recall("tickets", key)?.filters;
    // ponytail: any narrowing clears, not only one that hides the ticket;
    // checking would cost a read per jump. Narrow it if that annoys.
    if (
      !trashed &&
      filters &&
      (filters.query ||
        filters.plan ||
        filters.status ||
        filters.availability ||
        filters.tags ||
        filters.tagGroups.length ||
        filters.family ||
        filters.source !== "all")
    ) {
      setQuery("");
      setPlan("");
      setStatus("");
      setAvailability("");
      setTags("");
      setTagGroups([]);
      setFamily("");
      setSourceFilter("all");
    }
    setSelected(reference);
    setExpanded(false);
    setReveal(reference);
    return key;
  }
  /**
   * Show the place a history step names: its scope as it was left, and the
   * ticket that step had open. A ticket that is gone drops out quietly.
   */
  function restore(key: string | null, record: string | null) {
    const target = key ? ticketScopeOf(key) : null;
    if (target && !(key === scopeKey && active))
      showScope(target.kind, target.project, target.plan);
    setSelected(record);
    if (record)
      resolveSelected(record, (target?.kind ?? navigation.kind) === "trash");
    else setExpanded(false);
  }
  /** Open a ticket from a link, a chip or beside its origin: a step of its own. */
  function open(reference: string, target?: MentionTarget) {
    setSelected(reference, target);
    memory?.onOpen?.(reference, scopeKey);
  }
  return {
    layout,
    board,
    statusAction,
    source,
    setSource,
    sourceCounts,
    configuredSources,
    sourceEntries,
    githubIntegration,
    sourceCatalogFailure: sourceCatalog.failure,
    githubCatalogFailure: githubCatalog.failure,
    sourceCatalogLoading: sourceCatalog.status === "loading",
    readSourceEntries,
    sourceConnectionsChanged,
    sourceRefresh,
    sourceHealth,
    connectionRefreshes,
    verifiedCredentials,
    sourceHealthReadFailure,
    readSourceHealth,
    refreshSources,
    projects,
    patchProject,
    plans,
    plansKnown,
    plansFailure,
    refreshPlans,
    listKnown,
    filter,
    setFilter,
    query,
    setQuery,
    pages,
    resetPaging,
    showMore: () => setPages((value) => value + 1),
    matchingReferences,
    plan,
    setPlan,
    status,
    setStatus,
    tags,
    setTags,
    tagGroups,
    setTagGroups,
    tagVocabulary,
    availability,
    setAvailability,
    family,
    setFamily,
    trash,
    setTrash,
    tickets,
    counts,
    scopeTotal,
    total,
    grouped: !trash && !query,
    position,
    openAdjacent,
    readReviewQueue,
    selected,
    expanded,
    setExpanded,
    recallOpenTicket,
    planView,
    setPlanView,
    rememberScroll,
    settleScroll,
    scrollTop,
    mention,
    clearMention,
    setSelected,
    reveal,
    clearReveal,
    open,
    jump,
    restore,
    opened,
    clearOpened,
    markMentionReady,
    error,
    setError,
    listFailure,
    loading,
    revision,
    refresh,
    refreshCurrentScope,
    create,
    patchTicket,
    scopeName,
    scope,
    navigation,
    clearFilters,
    queryError,
    refreshFailed,
  };
}
