import { agentsRead } from "@/features/agents/reads-boot";
import { assignedName } from "./agent-picking";
import {
  AGENT,
  appliedFilters,
  fieldMissing,
  listFields,
  type FieldChoice,
  type ListSort,
} from "./field-views";
import {
  tagVocabularyForCollection,
  type TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import { combineGithubIntegration } from "@/lib/api/github";
import { useGithubChecks } from "@/features/settings/github-checks";
import {
  type Dispatch,
  type SetStateAction,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useSourceConnectionRefresh } from "./useSourceConnectionRefresh";
import { useTicketBoard } from "./useTicketBoard";
import {
  builtInBoardColumns,
  columnById,
  columnSpec,
  layoutBoardColumns,
  projectBoardColumns,
  statusColumnsFor,
  STATUS_NAME_FILTER,
  type BoardColumnSource,
} from "./board-columns";
import {
  boardStatusLayoutRead,
  workspaceStatusColumnsRead,
} from "./workspace-statuses";
import { WorkspaceFieldColumns } from "./workspace-fields";
import { useBoardStatus } from "./useBoardStatus";
import {
  client,
  type FieldInput,
  type FindFilter,
  type Project,
  type StatusCounts,
  type BrowseTicket,
  type Ticket,
  type TicketTagGroupFilter,
  type TicketTypeFilter,
} from "@/lib/api/client";
import {
  sourcesClient,
  type RefreshReport,
  type SourceEntry,
  type SourceHealth,
} from "@/lib/api/sources";
import { statusCountKey, ticketStatuses } from "@/lib/statuses";
import {
  loadPreferences,
  setPreference,
  usePreferences,
} from "@/lib/preferences";
import { describeFailure } from "@/lib/api/describe-failure";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { useWorkspaceChange } from "@/lib/workspace-change";
import {
  skip,
  ticketTagVocabularyRead,
  updateRead,
  usePagedRead,
  usePrime,
  useRead,
  useVisible,
  useWrote,
  type Fill,
} from "@/lib/workspace-reads";
import {
  PAGE_SIZE,
  githubRepositoriesRead,
  heldAgentFilterChoicesRead,
  plansRead,
  projectsRead,
  sourceCatalogRead,
  sourceCountsRead,
  sourceHealthRead,
  statusCountsRead,
  ticketListRead,
  type TicketListArgs,
} from "./ticket-workspace-reads";
import type { MentionTarget } from "./Backlinks";
import type { PlaceStore } from "@/app/navigation";
import type { ReadingPlace } from "./reading-place";
import { useSteady } from "@/lib/steady";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  ticketScopeKey,
  ticketScopeOf,
  type BoardScroll,
  type FlowPlace,
  type PlanViewMode,
  type TicketLayout,
  type TicketScope,
  type TicketsPlace,
} from "./tickets-place";
export { PAGE_SIZE } from "./ticket-workspace-reads";

function boardLimitsOf(
  columns: readonly {
    status: string;
    id?: string;
    tickets: readonly unknown[];
    error: string;
    loading: boolean;
  }[],
  previous?: Readonly<Record<string, number>>,
): Record<string, number> | undefined {
  const limits: Record<string, number> = {};
  let any = false;
  for (const column of columns) {
    const id = column.id ?? column.status;
    const extent =
      column.error || column.loading
        ? (previous?.[id] ?? column.tickets.length)
        : column.tickets.length;
    if (extent > PAGE_SIZE) {
      limits[id] = extent;
      any = true;
    }
  }
  return any ? limits : undefined;
}

const READ_PAGES_CONCURRENCY = 4;

/**
 * Reads the first `pages` pages of a result, PAGE_SIZE at a time (the core
 * caps one read at 100), stopping at a short page.
 */
async function readPages(filter: FindFilter, pages: number) {
  const tickets: BrowseTicket[] = [];
  for (let start = 0; start < pages; start += READ_PAGES_CONCURRENCY) {
    const end = Math.min(pages, start + READ_PAGES_CONCURRENCY);
    const wave = await Promise.all(
      Array.from({ length: end - start }, (_, index) =>
        client.findTicketRows({
          ...filter,
          offset: (start + index) * PAGE_SIZE,
          limit: PAGE_SIZE,
        }),
      ),
    );
    let short = false;
    for (const chunk of wave) {
      tickets.push(...chunk);
      if (chunk.length < PAGE_SIZE) {
        short = true;
        break;
      }
    }
    if (short) break;
  }
  // A ticket that moved between reads is listed once.
  return [...new Map(tickets.map((ticket) => [ticket.id, ticket])).values()];
}
type Filters = TicketsPlace["filters"];
/** The status filter holds a kind, one step ID, or a name shared by several steps. */
function statusCriteria(status: string, source = builtInBoardColumns) {
  const kind = ticketStatuses.find((known) => known === status);
  const ids = status.startsWith(STATUS_NAME_FILTER)
    ? source.filterStatuses
        ?.filter(
          ({ name }) => STATUS_NAME_FILTER + name.toLowerCase() === status,
        )
        .map(({ id }) => id)
    : status && !kind
      ? [status]
      : undefined;
  return {
    status: kind ?? null,
    ...(ids?.length && { project_statuses: ids }),
  };
}

function statusLayoutFilter(plan: string): FindFilter {
  return {
    query: "",
    project: null,
    unlinked: false,
    plan: plan || null,
    status: null,
    tags: [],
    availability: null,
    family: null,
    limit: 1,
    offset: 0,
  };
}

/** What each filter holds when it says nothing. */
const NO_FILTERS: Filters = {
  query: "",
  plan: "",
  status: "",
  availability: "",
  tags: "",
  tagGroups: [],
  family: "",
  source: "all",
};
/** The reading position a place owes the ticket it holds open, if it has one. */
const owedBy = (place: TicketsPlace | undefined) =>
  place?.selected && place.reading
    ? { reference: place.selected, top: place.reading }
    : null;
const sourceCriterion = (
  source: string,
): NonNullable<FindFilter["source"]> | null =>
  source === "all" ? null : source === "local" ? "Local" : { Provider: source };
/** The tag part of a read: names the vocabulary knows go by id. */
function tagCriteria(
  tags: string,
  groups: TicketTagGroupFilter[],
  definitions: readonly { id: string; name: string }[] | undefined,
) {
  const names = tags
    .split(",")
    .map((tag) => tag.trim())
    .filter(Boolean);
  const tagIds: string[] = [];
  const unmatchedNames: string[] = [];
  for (const name of names) {
    const id = definitions?.find((tag) => tag.name === name)?.id;
    if (id) tagIds.push(id);
    else if (definitions === undefined) unmatchedNames.push(name);
  }
  return {
    tags: unmatchedNames,
    ...(tagIds.length > 0 && { tag_ids: tagIds }),
    ...(groups.length > 0 && { tag_groups: groups }),
  };
}
function activeTagGroups(
  choices: TicketTagGroupFilter[],
  vocabulary: TicketTagVocabulary | undefined,
) {
  if (!vocabulary || !choices.length) return choices;
  // A workspace edit can remove a group or move one of its choices.
  return choices.flatMap((choice) => {
    if (!vocabulary.groups.some(({ id }) => id === choice.group_id)) return [];
    const ids = choice.tag_ids.filter((id) =>
      vocabulary.tags.some(
        (tag) => tag.id === id && tag.group_id === choice.group_id,
      ),
    );
    return ids.length || choice.include_empty
      ? [{ ...choice, tag_ids: ids }]
      : [];
  });
}

const EMPTY_SOURCES: SourceEntry[] = [];
const EMPTY_PROJECTS: Project[] = [];
const EMPTY_PLANS: {
  id: string;
  name: string;
  archived: boolean;
  purpose: string;
}[] = [];
const EMPTY_TICKETS: Ticket[] = [];
const EMPTY_SOURCE_HEALTH: SourceHealth = { refreshing: false, sources: [] };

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
    queueCounts?: {
      total?: number | undefined;
      ready: number;
      in_progress: number;
    } | null;
    active: boolean;
    /** A ticket opened from a link, a chip or beside its origin: a history step. */
    onOpen?: (reference: string, scopeKey: string) => void;
    /** The list walked to another ticket or closed it: the place on screen follows in the same update. */
    onWalk?: (reference: string | null) => void;
  },
) {
  const places = memory?.places;
  const active = memory?.active ?? true;
  const { ticketLayout, ticketGrouping } = usePreferences();
  const projectsState = useRead(projectsRead, undefined);
  const plansState = useRead(plansRead, undefined);
  const projects = projectsState.value ?? EMPTY_PROJECTS;
  const projectsKnown = projectsState.value !== undefined;
  const projectsWaiting = projectsState.status === "loading";
  const projectsFailure = projectsState.failure;
  const retryProjects = projectsState.retry;
  const plans = plansState.value ?? EMPTY_PLANS;
  const plansKnown = plansState.value !== undefined;
  const plansFailure = plansState.failure;
  const refreshPlans = plansState.retry;
  const [filter, setProjectFilter] = useState("all");
  const unlinked = filter === "unlinked";
  const usesWorkspaceStatuses =
    unlinked ||
    projects.some(
      ({ id, status_source }) => id === filter && status_source === "workspace",
    );
  const [navigation, setNavigation] = useState<TicketScope>({
    kind: "all",
    project: "all",
    plan: "",
  });
  // Archiving from the Plan itself keeps this visit open for Undo and
  // ticket edits. A later visit gets a new scope, even for the same Plan.
  const [archivedVisit, setArchivedVisit] = useState<{
    scope: TicketScope;
    confirmed: boolean;
  } | null>(null);
  const keepArchivedPlan = useCallback(
    () => setArchivedVisit({ scope: navigation, confirmed: false }),
    [navigation],
  );
  if (archivedVisit && archivedVisit.scope !== navigation) {
    setArchivedVisit(null);
  } else if (archivedVisit && plansState.current) {
    // An unrelated refresh can still show the active Plan while Archive runs.
    // Only treat an active read as reactivation after observing the archive.
    const archived = plans.some(
      (plan) => plan.id === navigation.plan && plan.archived,
    );
    if (archived !== archivedVisit.confirmed)
      setArchivedVisit(
        archived ? { scope: navigation, confirmed: true } : null,
      );
  }
  function scopeUnavailable(key: string | null): boolean {
    const scope = key ? ticketScopeOf(key) : null;
    if (!scope) return false;
    if (scope.plan)
      return (
        plansKnown &&
        !plans.some(
          (plan) =>
            plan.id === scope.plan &&
            (scope.includeArchived ||
              !plan.archived ||
              (active &&
                archivedVisit?.scope === navigation &&
                key === ticketScopeKey(navigation))),
        ) &&
        plansState.current
      );
    return (
      scope.project !== "all" &&
      scope.project !== "unlinked" &&
      projectsKnown &&
      !projects.some(
        (project) =>
          project.id === scope.project &&
          (scope.includeArchived || !project.archived),
      ) &&
      projectsState.current
    );
  }
  const [query, setSearchQuery] = useState("");
  // How many pages of PAGE_SIZE the list shows: "Show 50 more" adds one
  // (P17); every change of scope, search or filter starts again at one.
  const [pages, setPages] = useState(1);
  const resetPaging = useCallback(() => setPages(1), []);
  const [plan, setPlanFilter] = useState("");
  const [statusKept, setStatusFilter] = useState("");
  const [tags, setTagsFilter] = useState("");
  const [groupChoices, setTagGroupChoices] = useState<TicketTagGroupFilter[]>(
    [],
  );
  const [typeFilter, setTypeFilterState] = useState<TicketTypeFilter>();
  const [typeControlsOpen, setTypeControlsOpen] = useState(false);
  const types = useWorkflowSetup(
    active &&
      navigation.kind !== "trash" &&
      Boolean(
        typeControlsOpen ||
        typeFilter ||
        statusKept ||
        ticketGrouping === "type",
      ),
  ).value?.ticket_types;
  const typeFilterActive = Boolean(
    typeFilter?.include_empty ||
    typeFilter?.ids.some(
      (id) => !types || types.some((type) => type.id === id),
    ),
  );
  const sharedVocabulary = useRead(ticketTagVocabularyRead, null).value;
  const tagVocabulary = useMemo(
    () => tagVocabularyForCollection(sharedVocabulary, "tickets"),
    [sharedVocabulary],
  );
  const tagGroups = useMemo(
    () => activeTagGroups(groupChoices, tagVocabulary),
    [groupChoices, tagVocabulary],
  );
  const tagDefinitions = tags ? tagVocabulary?.tags : undefined;
  const tagFilters = useMemo(
    () => tagCriteria(tags, tagGroups, tagDefinitions),
    [tags, tagGroups, tagDefinitions],
  );
  const activePlan =
    plan && (!plansKnown || plans.some(({ id }) => id === plan)) ? plan : "";
  const broadStatusScope = navigation.kind !== "trash" && filter === "all";
  const statusNeedsScope =
    Boolean(statusKept) && !ticketStatuses.some((kind) => kind === statusKept);
  // A dormant private status can be active again when its Project changes source.
  const localStatusName = statusNeedsScope
    ? (projects.find(
        ({ retained_status_names }) =>
          retained_status_names?.[statusKept] !== undefined,
      )?.retained_status_names?.[statusKept] ??
      projects
        .flatMap(({ statuses }) => statuses ?? [])
        .find(({ id }) => id === statusKept)?.name)
    : undefined;
  const needsWorkspaceLayout = broadStatusScope || usesWorkspaceStatuses;
  const readsWorkspaceCatalog =
    needsWorkspaceLayout ||
    (statusNeedsScope && projectsKnown && localStatusName === undefined);
  const workspaceStatusCatalog = useRead(
    workspaceStatusColumnsRead,
    readsWorkspaceCatalog ? undefined : skip,
  );
  const readsBoardLayout =
    navigation.kind !== "trash" &&
    Boolean(
      (statusNeedsScope && (broadStatusScope || types?.length)) ||
      typeFilter ||
      (typeControlsOpen && types?.length) ||
      (broadStatusScope && activePlan) ||
      (broadStatusScope &&
        (workspaceStatusCatalog.value?.length ||
          tagFilters.tags.length ||
          tagFilters.tag_ids?.length ||
          tagFilters.tag_groups?.length)),
    );
  const boardStatusLayout = useRead(
    boardStatusLayoutRead,
    readsBoardLayout
      ? {
          ...statusLayoutFilter(activePlan),
          project: filter === "all" || unlinked ? null : filter,
          unlinked,
          ...tagFilters,
          ...(typeFilter && { ticket_types: typeFilter }),
        }
      : skip,
  );
  const needsWorkspaceCatalog =
    readsWorkspaceCatalog && workspaceStatusCatalog.value === undefined;
  const needsBoardLayout =
    readsBoardLayout && boardStatusLayout.value === undefined;
  // A label lookup for a paused status need not hold up rows or columns.
  const layoutReady =
    !(needsWorkspaceLayout && needsWorkspaceCatalog) && !needsBoardLayout;
  const retryWorkspaceCatalog =
    needsWorkspaceCatalog || workspaceStatusCatalog.failure !== null;
  const retryBoardLayout =
    needsBoardLayout || boardStatusLayout.failure !== null;
  const layoutFailure =
    workspaceStatusCatalog.failure ?? boardStatusLayout.failure;
  const retryWorkspaceStatusCatalog = workspaceStatusCatalog.retry;
  const retryBoardStatusLayout = boardStatusLayout.retry;
  const retryStatusLayout = useCallback(async () => {
    await Promise.all([
      ...(retryWorkspaceCatalog ? [retryWorkspaceStatusCatalog()] : []),
      ...(retryBoardLayout ? [retryBoardStatusLayout()] : []),
    ]);
  }, [
    retryWorkspaceCatalog,
    retryWorkspaceStatusCatalog,
    retryBoardLayout,
    retryBoardStatusLayout,
  ]);
  const ownStatuses = statusColumnsFor(
    unlinked ? null : filter,
    projects,
    workspaceStatusCatalog.value,
  );
  const readColumnSource = useMemo<BoardColumnSource | undefined>(
    () =>
      boardStatusLayout.value
        ? layoutBoardColumns(boardStatusLayout.value)
        : undefined,
    [boardStatusLayout.value],
  );
  const selectedStatus =
    readColumnSource && columnById(readColumnSource, statusKept);
  const matchingStatus = readColumnSource
    ? selectedStatus?.kind !== statusKept &&
      Boolean(
        selectedStatus?.kind && ticketStatuses.includes(selectedStatus.kind),
      )
    : ownStatuses?.some(({ id }) => id === statusKept);
  const statusScopeReady = layoutReady && projectsKnown;
  const status = !statusNeedsScope || matchingStatus ? statusKept : "";
  const savedStatusName =
    statusNeedsScope && !matchingStatus
      ? (localStatusName ??
        workspaceStatusCatalog.value?.find(({ id }) => id === statusKept)?.name)
      : undefined;
  const statusFilter = statusKept;
  const statusNameUnknown =
    readsWorkspaceCatalog && workspaceStatusCatalog.value === undefined;
  const statusMissing =
    statusScopeReady && statusFilter && !status
      ? {
          name:
            savedStatusName ??
            (statusFilter.startsWith(STATUS_NAME_FILTER)
              ? statusFilter.slice(STATUS_NAME_FILTER.length)
              : statusNameUnknown
                ? "Saved status"
                : "Status"),
          reason:
            savedStatusName || statusNameUnknown
              ? "Unavailable in this view"
              : "Deleted",
        }
      : undefined;
  const [availability, setAvailabilityFilter] = useState("");
  const [family, setFamilyFilter] = useState("");
  const [fieldChoices, setFieldChoiceState] = useState<FieldChoice[]>([]);
  // "all", "local", or a provider id such as "github".
  const [source, setSourceFilter] = useState("all");
  // The sources and what is saved for each. The source filter appears once one is saved.
  const sourceCatalog = useRead(sourceCatalogRead, undefined);
  const githubCatalog = useRead(githubRepositoriesRead, undefined);
  const githubChecks = useGithubChecks();
  const sourceEntries = sourceCatalog.value ?? EMPTY_SOURCES;
  const githubFailed = githubCatalog.failure !== null;
  const githubIntegration = useMemo(
    () =>
      combineGithubIntegration(
        githubCatalog.value ?? null,
        githubChecks.checks,
        githubFailed,
      ),
    [githubCatalog.value, githubChecks.checks, githubFailed],
  );
  const retryCatalog = sourceCatalog.retry;
  const sourceCatalogLoading = sourceCatalog.status === "loading";
  const catalogVisible = useVisible();
  const [catalogCheck, setCatalogCheck] = useState<{
    page: string;
    settled: boolean;
  } | null>(null);
  const checkSourceCatalogForPage = useCallback((page: string) => {
    setCatalogCheck((check) =>
      check?.page === page && !check.settled ? check : { page, settled: false },
    );
    return () => {
      setCatalogCheck((check) => (check?.page === page ? null : check));
    };
  }, []);
  const checkingPage = catalogCheck?.settled ? null : catalogCheck?.page;
  useEffect(() => {
    // A pending startup reply may predate entry to Settings. Wait for it so
    // Retry starts a new read after entry instead of joining the old query.
    if (!checkingPage || sourceCatalogLoading || !catalogVisible) return;
    let active = true;
    void retryCatalog().then(() => {
      // Settle in the same owner that reads the shared query, so the page sees
      // the new answer and the end of the check in the same render.
      if (active)
        setCatalogCheck((check) =>
          check?.page === checkingPage ? { ...check, settled: true } : check,
        );
    });
    return () => {
      active = false;
    };
  }, [checkingPage, retryCatalog, sourceCatalogLoading, catalogVisible]);
  const retryGithub = githubCatalog.retry;
  const readSourceEntries = useCallback(() => {
    void Promise.all([retryCatalog(), retryGithub()]);
  }, [retryCatalog, retryGithub]);
  const refreshGithubReadiness = githubChecks.refresh;
  const checkGithubAgain = githubChecks.checkAgain;
  const checkGithubReadiness = useCallback(() => {
    void checkGithubAgain();
  }, [checkGithubAgain]);
  const githubReadinessFailure =
    githubChecks.checks.phase === "failed" ? githubChecks.checks.failure : null;
  const configuredSources = [
    ...new Set(
      sourceEntries
        .filter((entry) => entry.saved)
        .map((entry) => entry.source.provider)
        .concat(githubIntegration?.repositories.length ? ["github"] : []),
    ),
  ];
  const sourceHealthState = useRead(sourceHealthRead, undefined);
  const sourceHealth = sourceHealthState.value ?? EMPTY_SOURCE_HEALTH;
  const retrySourceHealth = sourceHealthState.retry;
  const [verifiedCredentials, setVerifiedCredentials] = useState<
    ReadonlyMap<string, { account: string; read: number }>
  >(() => new Map());
  const [healthSettled, setHealthSettled] = useState(0);
  const [healthSync, setHealthSync] = useState({
    settled: 0,
    failed: false,
    failure: 0,
  });
  const healthRead = useRef(0);
  const healthMounted = useRef(true);
  useEffect(() => {
    healthMounted.current = true;
    return () => {
      healthMounted.current = false;
    };
  }, []);
  const healthFailedNow = sourceHealthState.failure !== null;
  if (
    healthSync.settled !== healthSettled ||
    healthSync.failed !== healthFailedNow
  ) {
    let latestVerified = 0;
    for (const evidence of verifiedCredentials.values()) {
      if (evidence.read > latestVerified) latestVerified = evidence.read;
    }
    const nextFailure = healthFailedNow
      ? Math.max(healthSettled, latestVerified)
      : 0;
    setHealthSync({
      settled: healthSettled,
      failed: healthFailedNow,
      failure: nextFailure,
    });
    if (!healthFailedNow && healthSettled > 0) {
      const hasSettled = [...verifiedCredentials.values()].some(
        (evidence) => evidence.read <= healthSettled,
      );
      if (hasSettled) {
        setVerifiedCredentials(
          (current) =>
            new Map(
              [...current].filter(
                ([, evidence]) => evidence.read > healthSettled,
              ),
            ),
        );
      }
    }
  }
  const sourceHealthReadFailure = healthSync.failure;
  const [sourceRefresh, setSourceRefresh] = useState<{
    running: boolean;
    report: RefreshReport | null;
    error: string;
    errorAt: string | null;
  }>({ running: false, report: null, error: "", errorAt: null });
  const [trash, setTrashState] = useState(false);
  // Next past the last shown ticket loads more and then opens the one after.
  const [pendingNext, setPendingNext] = useState<number | null>(null);
  const [selected, selectTicket] = useState<string | null>(null);
  // The open ticket takes the full width rather than sitting beside the list.
  const [expanded, setExpanded] = useState(false);
  // The view of the Plan on screen; other scopes ignore it.
  const [planView, setPlanView] = useState<PlanViewMode>("overview");
  // The List or Board this Plan was given; null until it is chosen, when the
  // shared preference applies.
  const [planLayout, setPlanLayout] = useState<TicketLayout | null>(null);
  const [mention, setMention] = useState<FollowedMention | null>(null);
  // The other scrolls the place keeps, and the reading position a recalled
  // ticket is still owed (given once, when its page is shown).
  const parts = useRef<{
    board?: BoardScroll;
    overview?: number;
    flow?: FlowPlace;
    reading?: { reference: string; top: number };
  }>({});
  const owedReading = useRef<{ reference: string; top: number } | null>(null);
  // Set when leaving Inbox for an explicit ticket (a jump, link or history step)
  // so the Inbox-exit recall does not overwrite that target.
  const skipInboxRecall = useRef(false);
  // The ticket a jump asked the list to scroll to, until its row is in view.
  const [reveal, setReveal] = useState<string | null>(null);
  const [revealNonce, setRevealNonce] = useState(0);
  // The same request, for the list read that decides whether to load more pages.
  const revealing = useRef<string | null>(null);
  const jumpToken = useRef(0);
  const revisionNow = useRef(0);
  const revealStatus = useRef<{
    reference: string;
    status: string;
    revision: number;
  } | null>(null);
  // While a jump finds out which filters hide its ticket, no list read is final.
  const [checkingFilters, setCheckingFilters] = useState(0);
  useLayoutEffect(() => {
    revealing.current = reveal;
  }, [reveal]);
  const selectedNow = useRef<string | null>(null);
  const filtersNow = useRef<Filters>(NO_FILTERS);
  // The filters and page count a jump set aside for its visit: the place keeps
  // `kept` and `pages` while the list shows `shown`, and both return on close.
  const aside = useRef<{
    kept: Filters;
    pages: number;
    shown: Filters;
  } | null>(null);
  const cancelJump = useCallback(() => {
    jumpToken.current += 1;
    revealStatus.current = null;
    if (revealing.current !== null) {
      revealing.current = null;
      setReveal(null);
    }
  }, []);
  const clearReveal = cancelJump;
  const wrapFilterSetter = useCallback(
    <S>(setter: Dispatch<SetStateAction<S>>): Dispatch<SetStateAction<S>> =>
      (next) => {
        cancelJump();
        setter(next);
      },
    [cancelJump],
  );
  const setFilter = useMemo(
    () => wrapFilterSetter(setProjectFilter),
    [wrapFilterSetter],
  );
  const setQuery = useMemo(
    () => wrapFilterSetter(setSearchQuery),
    [wrapFilterSetter],
  );
  const setPlan = useMemo(
    () => wrapFilterSetter(setPlanFilter),
    [wrapFilterSetter],
  );
  const setStatus = useMemo(
    () => wrapFilterSetter(setStatusFilter),
    [wrapFilterSetter],
  );
  const setTags = useMemo(
    () => wrapFilterSetter(setTagsFilter),
    [wrapFilterSetter],
  );
  const setTagGroups = useMemo(
    () => wrapFilterSetter(setTagGroupChoices),
    [wrapFilterSetter],
  );
  const setTypeFilter = useMemo(
    () => wrapFilterSetter(setTypeFilterState),
    [wrapFilterSetter],
  );
  const setAvailability = useMemo(
    () => wrapFilterSetter(setAvailabilityFilter),
    [wrapFilterSetter],
  );
  const setFamily = useMemo(
    () => wrapFilterSetter(setFamilyFilter),
    [wrapFilterSetter],
  );
  const setFieldChoices = useMemo(
    () => wrapFilterSetter(setFieldChoiceState),
    [wrapFilterSetter],
  );
  const setTrash = useMemo(
    () => wrapFilterSetter(setTrashState),
    [wrapFilterSetter],
  );
  // The Tickets opened in this session, least recently selected first. The
  // most recent keep their pages mounted (hidden unless selected); see TicketDetails.
  const [opened, setOpened] = useState<string[]>([]);
  // Every selection ends the previous mention; following a backlink starts one.
  const setSelected = useCallback(
    (reference: string | null, target?: MentionTarget) => {
      recall.current++;
      selectTicket(reference);
      selectedNow.current = reference;
      if (owedReading.current?.reference !== reference)
        owedReading.current = null;
      if (reference !== null && revealing.current !== reference) {
        cancelJump();
      }
      if (reference)
        setOpened((items) =>
          items.at(-1) === reference
            ? items
            : [...items.filter((item) => item !== reference), reference],
        );
      setMention(target ? { ...target, key: Date.now(), ready: false } : null);
    },
    [cancelJump],
  );
  const walkTo = useSteady(
    (reference: string | null, target?: MentionTarget) => {
      setSelected(reference, target);
      memory?.onWalk?.(reference);
    },
  );
  const clearMention = useCallback(() => setMention(null), []);
  // The list's scroll for the scope on screen. `settling` holds that scope's key
  // while its list loads, so the scrolling that load causes is not remembered.
  const scrolled = useRef({ scroll: 0, scrollTicketCount: 0 });
  // Counts every recall and scope change, so that a recalled ticket's check can
  // tell whether it still owns the selection when it answers.
  const recall = useRef(0);
  const settling = useRef<string | null>(null);
  const scopeKey = ticketScopeKey(navigation);
  useLayoutEffect(() => {
    filtersNow.current = {
      query,
      plan,
      status: statusFilter,
      availability,
      tags,
      tagGroups: groupChoices,
      ...(typeFilter && { typeFilter }),
      family,
      source,
      // Kept only when there is one, so a place without field filters is as before.
      ...(fieldChoices.length > 0 && { fieldChoices }),
    };
  }, [
    query,
    plan,
    statusFilter,
    availability,
    tags,
    groupChoices,
    typeFilter,
    family,
    source,
    fieldChoices,
  ]);
  // The place is written as the person works, while the workspace is on screen.
  // Leaving to the Inbox clears the open ticket without touching the place.
  useEffect(() => {
    if (!active) return;
    const shown: Filters = {
      query,
      plan,
      status: statusFilter,
      availability,
      tags,
      tagGroups: groupChoices,
      ...(typeFilter && { typeFilter }),
      family,
      source,
    };
    // A visit's cleared filters are not the person's; changing one takes over.
    if (
      aside.current &&
      JSON.stringify(shown) !== JSON.stringify(aside.current.shown)
    )
      aside.current = null;
    const savedPages = aside.current ? aside.current.pages : pages;
    places?.remember("tickets", scopeKey, {
      filters: aside.current?.kept ?? shown,
      selected,
      expanded,
      ...scrolled.current,
      ...(savedPages > 1 && { pages: savedPages }),
      planView,
      ...(planLayout && { layout: planLayout }),
      ...(parts.current.board && { board: parts.current.board }),
      ...(parts.current.overview !== undefined && {
        overview: parts.current.overview,
      }),
      ...(parts.current.flow && { flow: parts.current.flow }),
      ...(parts.current.reading?.reference === selected && {
        reading: parts.current.reading.top,
      }),
    });
  }, [
    active,
    places,
    scopeKey,
    query,
    plan,
    statusFilter,
    availability,
    tags,
    groupChoices,
    typeFilter,
    family,
    source,
    selected,
    expanded,
    pages,
    planView,
    planLayout,
  ]);
  const patchPlace = useCallback(
    (patch: Partial<TicketsPlace>) => {
      const place = places?.recall("tickets", scopeKey);
      if (place) places?.remember("tickets", scopeKey, { ...place, ...patch });
    },
    [places, scopeKey],
  );
  /** Remember where the Board is scrolled, across and in each column. */
  function rememberBoard(next: BoardScroll) {
    if (settling.current) return;
    const limits = parts.current.board?.limits;
    const board: BoardScroll = limits ? { ...next, limits } : next;
    parts.current.board = board;
    patchPlace({ board });
  }
  function rememberOverview(top: number) {
    parts.current.overview = top;
    patchPlace({ overview: top });
  }
  // Ticket pages hold this object, so it reads the latest place from a ref.
  const latest = useRef({ places, scopeKey, active });
  useLayoutEffect(() => {
    latest.current = { places, scopeKey, active };
  });
  const flowPlace = useCallback(() => parts.current.flow, []);
  const rememberFlow = useCallback((flow: FlowPlace) => {
    parts.current.flow = flow;
    const { places, scopeKey } = latest.current;
    const place = places?.recall("tickets", scopeKey);
    if (place) places?.remember("tickets", scopeKey, { ...place, flow });
  }, []);
  const enterInbox = useCallback(() => {
    skipInboxRecall.current = false;
  }, []);
  const openExternal = useCallback(
    (reference: string, target?: MentionTarget) => {
      skipInboxRecall.current = true;
      setSelected(reference, target);
    },
    [setSelected],
  );
  const reading = useMemo<ReadingPlace>(
    () => ({
      /** Remember how far the open ticket is read down. */
      remember(reference, top) {
        const { places, scopeKey, active } = latest.current;
        if (!active) return;
        parts.current.reading = { reference, top };
        owedReading.current = null;
        const place = places?.recall("tickets", scopeKey);
        if (place?.selected === reference)
          places?.remember("tickets", scopeKey, { ...place, reading: top });
      },
      /**
       * Where to read the ticket now shown from: the position a recalled place
       * owes it, else the top. Selecting another ticket, or reading on, ends
       * the debt.
       */
      of: (reference) =>
        owedReading.current?.reference === reference
          ? owedReading.current.top
          : 0,
    }),
    [],
  );
  const boardScroll = useCallback(() => parts.current.board, []);
  const overviewScroll = useCallback(() => parts.current.overview ?? 0, []);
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
    if (skipInboxRecall.current) {
      skipInboxRecall.current = false;
      return;
    }
    const place = places?.recall("tickets", scopeKey);
    setSelected(place?.selected ?? null);
    setExpanded(place?.expanded ?? false);
    if (place?.selected) {
      resolveSelected(place.selected, trash);
      owedReading.current = owedBy(place);
    }
  }
  const showFilters = useCallback((filters: Filters, nextPages = 1) => {
    setPlanFilter(filters.plan);
    setStatusFilter(filters.status);
    setAvailabilityFilter(filters.availability);
    setTagsFilter(filters.tags);
    setTagGroupChoices(filters.tagGroups);
    setTypeFilterState(filters.typeFilter);
    setFamilyFilter(filters.family);
    setFieldChoiceState(filters.fieldChoices ?? []);
    setSourceFilter(filters.source);
    setSearchQuery(filters.query);
    setPages(nextPages);
  }, []);
  // The visit ends with its ticket: the place's own filters come back.
  useEffect(() => {
    const held = aside.current;
    if (selected !== null || !held) return;
    aside.current = null;
    showFilters(held.kept, held.pages);
  }, [selected, showFilters]);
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
  // Pages key their reads on this revision, which moves with every workspace change.
  const workspaceChange = useWorkspaceChange();
  const revision = workspaceChange;
  useLayoutEffect(() => {
    revisionNow.current = revision;
  }, [revision]);
  // Only the scope's own fields matter to a fetch; depending on the object would
  // refetch whenever the same scope is chosen again.
  const scopeKind = navigation.kind;
  const scopePlan = navigation.plan;
  const layout = trash
    ? "list"
    : (navigation.plan && planLayout) || ticketLayout;
  const workspaceFields = useContext(WorkspaceFieldColumns);
  const missingField = useCallback(
    (id: string) =>
      projectsKnown && workspaceFields
        ? fieldMissing(id, projects, filter, workspaceFields)
        : null,
    [projectsKnown, projects, filter, workspaceFields],
  );
  const fields = useMemo(
    () => listFields(projects, filter, workspaceFields),
    [projects, filter, workspaceFields],
  );
  const fieldFilters = useMemo(
    () => appliedFilters(fieldChoices, (id) => missingField(id) !== null),
    [fieldChoices, missingField],
  );
  // Agents are read only where the list can filter by them.
  const savedAgents = useRead(
    agentsRead,
    fields.some(({ type }) => type === "agent") ||
      fieldChoices.some(({ field }) => field === AGENT)
      ? null
      : skip,
  ).value;
  const heldChoiceIds =
    fieldChoices
      .find(({ field }) => field === AGENT)
      ?.conditions.filter(
        ({ is, value }) =>
          is === "equals" && !savedAgents?.some(({ id }) => id === value),
      )
      .map(({ value }) => value) ?? [];
  const heldChoices = useRead(
    heldAgentFilterChoicesRead,
    savedAgents && heldChoiceIds.length ? heldChoiceIds : skip,
  ).value;
  // Each Project keeps its own order. A Plan's lists keep the usual one.
  const { ticketSort } = usePreferences();
  const chosenSort =
    !trash && !navigation.plan ? (ticketSort?.[filter] ?? null) : null;
  const sortMissing =
    chosenSort && !["updated", "created"].includes(chosenSort.by)
      ? missingField(chosenSort.by)
      : null;
  const sortBy = sortMissing ? undefined : chosenSort?.by;
  const sortDescending = chosenSort?.descending ?? true;
  const sortedBy = fields.find(({ id }) => id === sortBy);
  function setSort(next: ListSort) {
    const rest = { ...ticketSort };
    delete rest[filter];
    // Newest created first is every list's own order: nothing to keep.
    const usual = next.by === "created" && next.descending;
    if (
      !setPreference("ticketSort", usual ? rest : { ...rest, [filter]: next })
    )
      setError(
        "Couldn't remember the sort order. This window can't store preferences right now.",
      );
    resetPaging();
  }
  const filterArgs = useMemo<FindFilter>(
    () => ({
      query,
      project: filter === "all" || filter === "unlinked" ? null : filter,
      unlinked: filter === "unlinked",
      plan: activePlan || null,
      ...statusCriteria(status, readColumnSource),
      ...tagFilters,
      ...(typeFilter && { ticket_types: typeFilter }),
      availability: availability || null,
      family: family || null,
      source: sourceCriterion(source),
      ...(fieldFilters.length > 0 && { fields: fieldFilters }),
      ...(sortBy && {
        sort: { by: sortBy, descending: sortDescending },
      }),
      order: query ? "Newest" : "Workflow",
      limit: PAGE_SIZE,
      offset: 0,
    }),
    [
      query,
      filter,
      activePlan,
      status,
      readColumnSource,
      tagFilters,
      typeFilter,
      availability,
      family,
      source,
      fieldFilters,
      sortBy,
      sortDescending,
    ],
  );
  const canGroupByType = layout === "list" && !trash && !!types?.length;
  const groupedByType = canGroupByType && ticketGrouping === "type";
  function setGrouping(next: "status" | "type") {
    if (!setPreference("ticketGrouping", next))
      setError(
        "Couldn't remember how tickets are grouped. This window can't store preferences right now.",
      );
    resetPaging();
  }
  const listFilterArgs = useMemo<FindFilter>(
    () => (groupedByType ? { ...filterArgs, order: "Type" } : filterArgs),
    [filterArgs, groupedByType],
  );
  const boardLimits = useCallback(() => parts.current.board?.limits, []);
  const boardActive =
    active &&
    layout === "board" &&
    (!navigation.plan || planView === "tickets");
  // Only a saved named status needs its scope resolved before querying the list.
  const listActive =
    (layout !== "board" || trash) &&
    (!statusNeedsScope ||
      (layoutReady && (needsWorkspaceLayout || projectsKnown)));
  const statusCountsState = useRead(
    statusCountsRead,
    trash || !listActive ? skip : listFilterArgs,
    { keepPreviousData: true },
  );
  const listLayout = statusCountsState.current
    ? statusCountsState.value?.layout
    : undefined;
  const scopeColumnSource = useMemo(
    () =>
      readColumnSource ??
      (listLayout
        ? layoutBoardColumns(listLayout)
        : ownStatuses?.length
          ? projectBoardColumns(ownStatuses)
          : builtInBoardColumns),
    [readColumnSource, listLayout, ownStatuses],
  );
  const board = useTicketBoard(
    filterArgs,
    // Do not ask for built-in columns while the catalog for this scope is unknown.
    boardActive && !(filterArgs.project && projectsWaiting) && layoutReady,
    boardLimits,
    scopeColumnSource,
    readsBoardLayout,
  );
  const columnSource =
    (boardActive ? board.source : undefined) ?? scopeColumnSource;
  const retryBoardFailed = board.retryFailed;
  const loadMoreBoard = useRef(board.loadMore);
  useLayoutEffect(() => {
    loadMoreBoard.current = board.loadMore;
  });
  const boardSettled =
    layout === "board" &&
    layoutReady &&
    !board.columns.some((column) => column.loading);
  useEffect(() => {
    if (!active || !boardSettled || settling.current) return;
    const current = parts.current.board;
    const limits = boardLimitsOf(board.columns, current?.limits);
    if (JSON.stringify(current?.limits) === JSON.stringify(limits)) return;
    const next: BoardScroll = {
      left: current?.left ?? 0,
      columns: current?.columns ?? {},
      ...(limits && { limits }),
    };
    parts.current.board = next;
    const { places, scopeKey } = latest.current;
    const place = places?.recall("tickets", scopeKey);
    if (place) places?.remember("tickets", scopeKey, { ...place, board: next });
  }, [active, boardSettled, board.columns]);
  // A jump while All tickets uses Board pages the target's column until its
  // card is loaded so TicketBoard can unfold (if folded) and scroll to it.
  useEffect(() => {
    if (!reveal || layout !== "board" || trash || checkingFilters > 0) return;
    if (
      board.columns.some((column) =>
        column.tickets.some((item) => item.reference === reveal),
      )
    )
      return;
    let current = true;
    const step = (targetStatus: string) => {
      if (!current || revealing.current !== reveal) return;
      const column = board.columns.find(
        (item) => columnSpec(item).id === targetStatus,
      );
      if (!column || column.loading || !column.current) return;
      if (
        column.error ||
        column.total === null ||
        column.tickets.length >= column.total
      ) {
        clearReveal();
        return;
      }
      void loadMoreBoard.current(targetStatus);
    };
    if (
      revealStatus.current?.reference === reveal &&
      revealStatus.current.revision === revision
    ) {
      step(revealStatus.current.status);
    } else {
      const token = jumpToken.current;
      void client.showTicket(reveal).then(
        (ticket) => {
          if (
            !current ||
            jumpToken.current !== token ||
            revealing.current !== reveal
          )
            return;
          if (ticket.trashed !== trash) {
            clearReveal();
            return;
          }
          const column = (board.source ?? builtInBoardColumns).columnOf(ticket);
          revealStatus.current = {
            reference: reveal,
            status: column,
            revision,
          };
          step(column);
        },
        () => {
          if (
            current &&
            jumpToken.current === token &&
            revealing.current === reveal
          )
            clearReveal();
        },
      );
    }
    return () => {
      current = false;
    };
  }, [
    reveal,
    revealNonce,
    revision,
    layout,
    trash,
    board.columns,
    board.source,
    checkingFilters,
    clearReveal,
  ]);
  const listArgs = useMemo<TicketListArgs>(
    () => (trash ? { trash: true } : { trash: false, filter: listFilterArgs }),
    [trash, listFilterArgs],
  );
  // What the scope alone would list, so a filtered list can say "N of M".
  const unfiltered = useMemo<FindFilter>(() => {
    const scope = { ...filterArgs };
    delete scope.ticket_types;
    return {
      ...scope,
      query: "",
      plan: scopePlan || null,
      status: scopeKind === "progress" ? "In progress" : null,
      ...(filterArgs.project_statuses && { project_statuses: [] }),
      tags: [],
      ...(filterArgs.tag_ids && { tag_ids: [] }),
      ...(filterArgs.tag_groups && { tag_groups: [] }),
      ...(filterArgs.fields && { fields: [] }),
      availability: scopeKind === "ready" ? "Ready" : null,
      family: null,
      order: "Workflow",
    };
  }, [filterArgs, scopePlan, scopeKind]);
  const scoped = useMemo(
    () =>
      JSON.stringify({ ...unfiltered, order: 0 }) ===
      JSON.stringify({
        ...filterArgs,
        order: 0,
        ...(!typeFilterActive && { ticket_types: undefined }),
      }),
    [unfiltered, filterArgs, typeFilterActive],
  );
  const ticketListState = usePagedRead(ticketListRead, listArgs, {
    active: listActive,
    keepPreviousData: true,
  });
  const showAvailabilityCounts =
    !trash && (!scopePlan || planView === "tickets");
  const exactKinds =
    filterArgs.project_statuses?.map(
      (id) => columnById(columnSource, id).kind,
    ) ?? [];
  const [firstKind] = exactKinds;
  const statusKind =
    firstKind && exactKinds.every((kind) => kind === firstKind)
      ? firstKind
      : filterArgs.status;
  const readyAvailabilityPossible =
    showAvailabilityCounts && (statusKind === null || statusKind === "Todo");
  const blockedStatusKind =
    scopeKind === "progress" && !filterArgs.project_statuses?.[0]
      ? null
      : statusKind;
  const blockedAvailabilityPossible =
    showAvailabilityCounts &&
    (blockedStatusKind === null || blockedStatusKind === "Todo");
  const readyFilterArgs = useMemo(
    () =>
      readyAvailabilityPossible
        ? { ...filterArgs, availability: "Ready" }
        : skip,
    [readyAvailabilityPossible, filterArgs],
  );
  const blockedFilterArgs = useMemo(
    () =>
      blockedAvailabilityPossible
        ? {
            ...filterArgs,
            availability: "Blocked",
            ...(scopeKind === "progress" && { status: null }),
          }
        : skip,
    [blockedAvailabilityPossible, filterArgs, scopeKind],
  );
  const readyCountRead = useRead(statusCountsRead, readyFilterArgs, { active })
    .value?.total;
  const blockedCountRead = useRead(statusCountsRead, blockedFilterArgs, {
    active,
  }).value?.total;
  const readyCount = showAvailabilityCounts
    ? readyAvailabilityPossible
      ? readyCountRead
      : 0
    : undefined;
  const blockedCount = showAvailabilityCounts
    ? blockedAvailabilityPossible
      ? blockedCountRead
      : 0
    : undefined;
  const sourceCountsNeeded =
    !trash && (configuredSources.length > 0 || source !== "all");
  const sourceCountsState = useRead(
    sourceCountsRead,
    sourceCountsNeeded ? filterArgs : skip,
    { active, keepPreviousData: true },
  );
  const scopeTotalState = useRead(
    statusCountsRead,
    trash || scoped ? skip : unfiltered,
    { active, keepPreviousData: true },
  );
  const prime = usePrime();
  const patchTicket = useCallback(
    (updated: Ticket) => {
      prime({ ticket: updated });
    },
    [prime],
  );
  const listTickets =
    (layoutReady && ticketListState.value?.tickets) || EMPTY_TICKETS;
  const boardTickets = useMemo(
    () =>
      layout === "board"
        ? board.columns.flatMap((column) => column.tickets)
        : EMPTY_TICKETS,
    [layout, board.columns],
  );
  const tickets = layout === "board" ? boardTickets : listTickets;
  // Include retained choices of saved filters even when those tickets are off this page.
  const agents = useMemo(() => {
    if (!savedAgents) return savedAgents;
    const removed = new Map(
      [
        ...(heldChoices ?? []),
        ...tickets.flatMap(({ assigned_agent }) =>
          assigned_agent && !assigned_agent.available ? [assigned_agent] : [],
        ),
      ].map((held) => [
        held.id,
        { ...held, name: `${assignedName(held)} (unavailable)` },
      ]),
    );
    return [...savedAgents, ...removed.values()];
  }, [heldChoices, savedAgents, tickets]);
  // The counts describe the whole filtered result; they are null in Trash,
  // which lists tickets flat. On Board, column totals authoritatively sum counts.
  const boardCounts = useMemo<StatusCounts | null>(() => {
    if (layout !== "board") return null;
    let summed = 0;
    const next: StatusCounts = {
      total: 0,
      todo: 0,
      in_progress: 0,
      in_review: 0,
      done: 0,
      canceled: 0,
      duplicate: 0,
    };
    const unmapped = { ...next };
    const exact: Record<string, number> = {};
    for (const column of board.columns) {
      if (column.total === null) return null;
      next[statusCountKey[column.status]] += column.total;
      // A Project's own status is counted by itself, too.
      if (column.id && column.id !== column.status)
        exact[column.id] = column.total;
      else unmapped[statusCountKey[column.status]] = column.total;
      summed += column.total;
    }
    next.total = summed;
    if (Object.keys(exact).length) next.project_statuses = exact;
    if (board.source?.defaultColumn) next.unmapped_statuses = unmapped;
    return next;
  }, [layout, board.columns, board.source]);
  const counts = trash
    ? null
    : layout === "board"
      ? boardCounts
      : (statusCountsState.value ?? null);
  const sourceCounts = sourceCountsNeeded
    ? (sourceCountsState.value ?? null)
    : null;
  // How many tickets the scope holds without search or filters; null while
  // nothing is narrowing it.
  const scopeTotal =
    trash || scoped ? null : (scopeTotalState.value?.total ?? null);
  const loadedPages = ticketListState.value?.pageCount ?? 0;
  const listTicketCount = listTickets.length;
  /** Remember where the list is scrolled. */
  const rememberScroll = useCallback(
    (top: number, interrupt = false) => {
      if (settling.current) {
        if (!interrupt || settling.current !== scopeKey) return;
        settling.current = null;
      }
      scrolled.current = { scroll: top, scrollTicketCount: listTicketCount };
      patchPlace(scrolled.current);
    },
    [listTicketCount, patchPlace, scopeKey],
  );
  const restoringPages =
    layout === "list" &&
    loadedPages < pages &&
    ticketListState.more &&
    !ticketListState.failure;
  const settleScroll = useCallback(
    (
      loadingNow: boolean,
      applyList?: (top: number, resultShortened: boolean) => boolean,
    ) => {
      if (settling.current && settling.current !== scopeKey) return null;
      if (
        settling.current &&
        (loadingNow || (restoringPages && !revealing.current))
      )
        return null;
      const { scroll: top, scrollTicketCount } = scrolled.current;
      // Rows may be present before layout can reach the remembered offset.
      if (
        applyList?.(top, listTicketCount < scrollTicketCount) === false &&
        !revealing.current
      ) {
        settling.current = scopeKey;
        return null;
      }
      settling.current = null;
      return top;
    },
    [listTicketCount, scopeKey, restoringPages],
  );
  const loading =
    (!layoutReady && !layoutFailure) ||
    (layout === "board"
      ? board.columns.some((column) => column.loading)
      : ticketListState.status === "loading" ||
        (!trash && statusCountsState.status === "loading"));
  const listKnown =
    layout === "board"
      ? boardCounts !== null
      : layoutReady &&
        ticketListState.status === "ready" &&
        (trash || statusCountsState.status === "ready");
  const listFailure =
    layoutFailure ??
    (layout === "board"
      ? null
      : (ticketListState.failure ??
        (trash ? null : statusCountsState.failure)));
  const queryError =
    (!layoutReady && layoutFailure !== null) ||
    (layout === "board"
      ? board.columns.every(
          (column) => Boolean(column.error) && column.total === null,
        )
      : ticketListState.status === "failed" ||
        (!trash && statusCountsState.status === "failed"));
  const refreshFailed =
    layout !== "board" && !queryError && listFailure !== null;
  const pendingProjectFills = useRef<Fill[]>([]);
  const retryLayout = !layoutReady || layoutFailure !== null;
  const retryList = useCallback(async () => {
    if (retryLayout && !listActive) {
      await retryStatusLayout();
      return;
    }
    if (layout === "board") {
      await Promise.all([
        retryBoardFailed(),
        ...(trash
          ? []
          : [
              ...(sourceCountsNeeded ? [sourceCountsState.retry()] : []),
              ...(!scoped ? [scopeTotalState.retry()] : []),
            ]),
      ]);
      return;
    }
    await Promise.all([
      ...(retryLayout ? [retryStatusLayout()] : []),
      ticketListState.retry(),
      ...(trash
        ? []
        : [
            statusCountsState.retry(),
            ...(sourceCountsNeeded ? [sourceCountsState.retry()] : []),
            ...(!scoped ? [scopeTotalState.retry()] : []),
          ]),
    ]);
  }, [
    layout,
    listActive,
    retryLayout,
    retryStatusLayout,
    retryBoardFailed,
    ticketListState,
    trash,
    sourceCountsNeeded,
    statusCountsState,
    sourceCountsState,
    scoped,
    scopeTotalState,
  ]);
  const refresh = useCallback(
    async (options?: RefreshOptions) => {
      if (options?.reportFailure) {
        await retryList();
        return;
      }
      const fills = pendingProjectFills.current.splice(0);
      await wrote(fills.length > 0 ? { fills } : undefined);
    },
    [retryList, wrote],
  );
  const refreshCurrentScope = useCallback(async () => {
    await refresh();
  }, [refresh]);
  const showMore = useCallback(() => {
    setPages((value) => value + 1);
    if (
      !trash &&
      ticketListState.status === "ready" &&
      !ticketListState.loadingMore &&
      !ticketListState.failure &&
      ticketListState.more
    ) {
      ticketListState.showMore();
    }
  }, [trash, ticketListState]);
  useEffect(() => {
    if (
      !trash &&
      ticketListState.status === "ready" &&
      !ticketListState.loadingMore &&
      !ticketListState.failure &&
      ticketListState.more &&
      loadedPages < pages
    ) {
      ticketListState.showMore();
    }
  }, [trash, ticketListState, loadedPages, pages]);
  // A jump's ticket is on a page not yet read: read on until its row is
  // listed (the list scrolls to it) or the result ends.
  const revealBoardCurrent =
    reveal === null || layout !== "board"
      ? true
      : revealStatus.current?.reference !== reveal
        ? true
        : (board.columns.find(
            (column) => columnSpec(column).id === revealStatus.current?.status,
          )?.current ?? true);
  const revealCurrent =
    reveal === null
      ? true
      : layout === "board"
        ? revealBoardCurrent
        : ticketListState.status === "ready" && ticketListState.current;
  useEffect(() => {
    if (
      reveal === null ||
      layout === "board" ||
      checkingFilters !== 0 ||
      !revealCurrent ||
      ticketListState.loadingMore ||
      ticketListState.failure ||
      tickets.some((item) => item.reference === reveal)
    ) {
      return;
    }
    if (trash || !ticketListState.more) {
      clearReveal();
    } else if (pages <= loadedPages) {
      ticketListState.showMore();
    }
  }, [
    reveal,
    layout,
    checkingFilters,
    revealCurrent,
    ticketListState,
    tickets,
    trash,
    pages,
    loadedPages,
    clearReveal,
  ]);
  const revealReady = reveal !== null && checkingFilters === 0 && revealCurrent;
  const readSourceHealth = useCallback(
    (verified?: { connection: string; account: string }) => {
      const request = ++healthRead.current;
      if (verified) {
        setVerifiedCredentials((current) =>
          new Map(current).set(verified.connection, {
            account: verified.account,
            read: request,
          }),
        );
      }
      void retrySourceHealth().then(() => {
        if (healthMounted.current) {
          setHealthSettled((current) => Math.max(current, request));
        }
      });
    },
    [retrySourceHealth],
  );
  const connectionRefreshes = useSourceConnectionRefresh(
    sourceHealth.sources,
    readSourceHealth,
  );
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
              ({ source, saved }) =>
                source.provider !== added.source.provider ||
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
  if (!loading && pendingNext !== null && tickets.length > pendingNext) {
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
    // report catches the token up and moves the shared version, which reloads
    // the list once.
    await wrote();
  }
  function setSource(next: string) {
    cancelJump();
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
    projectStatus?: string,
    ticketType?: string,
    fieldValues?: Record<string, FieldInput>,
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
      projectStatus,
      ticketType || undefined,
      fieldValues,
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
  const patchProject = useCallback(
    (updated: Project) => {
      pendingProjectFills.current.push(
        updateRead(
          projectsRead,
          undefined,
          (items) =>
            items.map((item) =>
              // A write returns the Project without its statuses.
              item.id === updated.id ? { ...item, ...updated } : item,
            ),
          EMPTY_PROJECTS,
        ),
      );
      queueMicrotask(() => {
        if (pendingProjectFills.current.length > 0)
          void wrote({ fills: pendingProjectFills.current.splice(0) });
      });
    },
    [wrote],
  );
  // The write report for the workspace's own writes (see `useTicketChanged`).
  const changed = useCallback(
    (updated: Ticket) => wrote({ ticket: updated }),
    [wrote],
  );
  const statusAction = useBoardStatus({
    board,
    refresh,
    patchTicket,
    changed,
  });
  const total = counts ? counts.total : tickets.length;
  /** A ticket's place in the whole result; null when it is not among the loaded rows. */
  function positionFor(reference: string | null): TicketListPosition | null {
    const index = tickets.findIndex((item) => item.reference === reference);
    const ticket = tickets[index];
    if (!ticket) return null;
    if (groupedByType) {
      const type = ticket.ticket_type;
      const group = tickets.filter((item) => item.ticket_type?.id === type?.id);
      const count =
        counts?.ticket_types?.find(
          ({ ticket_type }) => ticket_type?.id === type?.id,
        )?.count ?? 0;
      return {
        index: index + 1,
        total,
        statusGroup: {
          status: type?.name ?? "No type",
          index: group.findIndex((item) => item.reference === reference) + 1,
          total: Math.max(group.length, count),
        },
      };
    }
    const column = columnById(columnSource, columnSource.columnOf(ticket));
    const group = tickets.filter(
      (item) => columnSource.columnOf(item) === column.id,
    );
    const groupCount = counts ? columnSource.total(counts, column) : 0;
    return {
      index: index + 1,
      total,
      statusGroup: {
        status: column.name,
        index: group.findIndex((item) => item.reference === reference) + 1,
        // Counts include later pages. A just-saved status can move the row
        // before those counts refresh, so the loaded group is the minimum.
        total: Math.max(group.length, groupCount),
      },
    };
  }
  const selectedIndex = tickets.findIndex(
    (item) => item.reference === selected,
  );
  const position = positionFor(selected);
  function openAdjacent(direction: 1 | -1) {
    if (selectedIndex < 0) return;
    const next = tickets[selectedIndex + direction];
    if (next) {
      walkTo(next.reference);
    } else if (
      direction === 1 &&
      layout !== "board" &&
      tickets.length < total
    ) {
      // The position stays put (and Next keeps focus) while more load.
      setPendingNext(selectedIndex + 1);
      showMore();
    }
  }
  // A decision needs the queue before the write can remove its row from the
  // results. Read beyond the loaded page only when the review count requires it.
  async function readReviewQueue(fresh = false) {
    if (trash || (statusKind && statusKind !== "In review")) return [];
    const reviewFilter: FindFilter =
      exactKinds.length > 1
        ? { ...filterArgs, board_kind: "In review" }
        : exactKinds.length
          ? filterArgs
          : { ...filterArgs, status: "In review" };
    if (fresh) {
      const { total } = await client.countTickets(reviewFilter);
      return readPages(reviewFilter, Math.ceil(total / PAGE_SIZE));
    }
    // The Board may hold more than one column of this kind.
    const columns = board.columns.filter(
      ({ status }) => status === "In review",
    );
    const loaded =
      layout === "board"
        ? columns.flatMap((column) => column.tickets)
        : tickets.filter(({ status }) => status === "In review");
    const reviewCount =
      layout !== "board"
        ? counts?.in_review
        : columns.every((column) => column.total !== null)
          ? columns.reduce((sum, column) => sum + (column.total ?? 0), 0)
          : null;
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
    cancelJump();
    setPlanFilter(navigation.plan);
    setStatusFilter(navigation.kind === "progress" ? "In progress" : "");
    setAvailabilityFilter(navigation.kind === "ready" ? "Ready" : "");
    setTagsFilter("");
    setTagGroupChoices([]);
    setTypeFilterState(undefined);
    setFamilyFilter("");
    setFieldChoiceState([]);
    setPages(1);
  }
  function scope(
    next: "all" | "ready" | "progress" | "trash",
    project = "all",
    planId = "",
  ) {
    const archived = planId
      ? plans.find((plan) => plan.id === planId)?.archived
      : projects.find((item) => item.id === project)?.archived;
    setView("tickets", {
      key: showScope({
        kind: next,
        project,
        plan: planId,
        ...(archived && { includeArchived: true }),
      }),
    });
  }
  function leaveUnavailableScope() {
    showScope(
      { kind: "all", project: "all", plan: "" },
      { skipSelection: true },
    );
  }
  /** Show a scope as it was left, and return its key; the caller adds the step. */
  function showScope(
    target: TicketScope,
    { afresh = true, skipSelection = false } = {},
  ): string {
    // Choosing the scope already on screen starts it afresh; coming back to a
    // scope shows it as it was left. Checks of earlier recalls no longer apply.
    recall.current++;
    cancelJump();
    skipInboxRecall.current = true;
    const { kind: next, project, plan: planId } = target;
    const key = ticketScopeKey(target);
    const remembered =
      key === scopeKey && active && afresh
        ? undefined
        : places?.recall("tickets", key);
    const place =
      skipSelection && remembered
        ? { ...remembered, selected: null, expanded: false }
        : remembered;
    const filters: Filters = place?.filters ?? {
      ...NO_FILTERS,
      plan: planId,
      status: next === "progress" ? "In progress" : "",
      availability: next === "ready" ? "Ready" : "",
    };
    aside.current = null;
    setPendingNext(null);
    // Trash lists only trashed tickets; an open ticket from another scope would
    // sit beside it as "outside the current results", so entering or leaving
    // Trash starts without a selection.
    if ((next === "trash") !== trash) selectTicket(null);
    // A new scope opens on its own list, not on a ticket left over from the
    // previous one (it would sit full-width as "outside the current results").
    if (key !== scopeKey) {
      setSelected(null);
    }
    setNavigation(target);
    setPlanView(place?.planView ?? "overview");
    setPlanLayout(place?.layout ?? null);
    setTrashState(next === "trash");
    setProjectFilter(project);
    showFilters(filters, place?.pages ?? 1);
    if (place) {
      setSelected(place.selected);
      setExpanded(place.expanded);
      if (place.selected) resolveSelected(place.selected, next === "trash");
    } else if (!active || skipSelection) {
      setSelected(null);
      setExpanded(false);
    }
    owedReading.current = owedBy(place);
    if (key !== scopeKey || !active) {
      scrolled.current = {
        scroll: place?.scroll ?? 0,
        scrollTicketCount: place?.scrollTicketCount ?? 0,
      };
      parts.current = {
        ...(place?.board && { board: place.board }),
        ...(place?.overview !== undefined && { overview: place.overview }),
        ...(place?.flow && { flow: place.flow }),
        ...(place?.selected &&
          place.reading !== undefined && {
            reading: { reference: place.selected, top: place.reading },
          }),
      };
    }
    if (key !== scopeKey) {
      settling.current = key;
    }
    return key;
  }
  /**
   * A palette jump: show the ticket where it lives, on its row. That is Trash
   * for a trashed ticket and otherwise All tickets, as it was left. Only the
   * filters that would hide the ticket are cleared, and only for this visit: the
   * place keeps them, and they return when the ticket closes. Returns the
   * scope's key; the caller adds the history step.
   */
  function jump(reference: string, trashed: boolean): string {
    const key = showScope(
      { kind: trashed ? "trash" : "all", project: "all", plan: "" },
      { afresh: false },
    );
    if (key === scopeKey) settling.current = null;
    skipInboxRecall.current = true;
    setSelected(reference);
    setExpanded(false);
    const token = ++jumpToken.current;
    revealStatus.current = null;
    revealing.current = reference;
    setReveal(reference);
    setRevealNonce((count) => count + 1);
    const remembered = places?.recall("tickets", key);
    const kept = remembered?.filters;
    const keptPages = remembered?.pages ?? 1;
    if (!trashed && kept)
      void setAsideHiding(reference, kept, keptPages, recall.current, token);
    return key;
  }
  /**
   * Finds which of `kept`'s filters hide the ticket, by asking the core whether
   * it matches each one alone, and shows the list without them.
   */
  async function setAsideHiding(
    reference: string,
    kept: Filters,
    keptPages: number,
    visit: number,
    token: number,
  ) {
    const base: FindFilter = {
      ...statusLayoutFilter(""),
      order: "Workflow",
    };
    const definitions = kept.tags ? tagVocabulary?.tags : undefined;
    const groups = activeTagGroups(kept.tagGroups, tagVocabulary);
    const savedStatus = statusCriteria(kept.status, readColumnSource);
    const savedExact = Boolean(kept.status && !savedStatus.status);
    const narrowing: [keyof Filters, Partial<FindFilter>][] = [
      ["query", { query: kept.query, order: "Newest" }],
      ["plan", { plan: kept.plan || null }],
      ["status", savedStatus],
      ["availability", { availability: kept.availability || null }],
      ["tags", tagCriteria(kept.tags, [], definitions)],
      ["tagGroups", tagCriteria("", groups, undefined)],
      ["typeFilter", kept.typeFilter ? { ticket_types: kept.typeFilter } : {}],
      ["family", { family: kept.family || null }],
      [
        "fieldChoices",
        { fields: appliedFilters(kept.fieldChoices ?? [], () => false) },
      ],
      ["source", { source: sourceCriterion(kept.source) }],
    ];
    const narrowed = narrowing.filter(
      ([name]) =>
        JSON.stringify(kept[name]) !== JSON.stringify(NO_FILTERS[name]),
    );
    if (!narrowed.length) return;
    setCheckingFilters((count) => count + 1);
    let hiding: (keyof Filters)[] = [];
    try {
      while (jumpToken.current === token) {
        const startedAtRevision = revisionNow.current;
        const { id } = await client.showTicket(reference);
        if (jumpToken.current !== token) return;
        const matches = async (criteria: Partial<FindFilter>) => {
          const { items } = await client.findTicketMetadata(
            { ...base, ...criteria },
            [id],
          );
          return items.length > 0;
        };
        const found = (
          await Promise.all(
            narrowed.map(async ([name, criteria]) => {
              if (name === "status" && savedExact) return null;
              return (await matches(criteria)) ? null : name;
            }),
          )
        ).filter((name) => name !== null);
        if (jumpToken.current !== token) return;
        if (savedExact) {
          const destination = {
            ...statusLayoutFilter(found.includes("plan") ? "" : kept.plan),
            ...(!found.includes("typeFilter") &&
              kept.typeFilter && { ticket_types: kept.typeFilter }),
            ...tagCriteria(
              found.includes("tags") ? "" : kept.tags,
              found.includes("tagGroups") ? [] : groups,
              definitions,
            ),
          };
          // Retry a transient layout failure before deciding whether the status applies.
          const layout = await client
            .boardStatusLayout(destination)
            .catch(() =>
              jumpToken.current === token &&
              revisionNow.current === startedAtRevision
                ? client.boardStatusLayout(destination)
                : null,
            )
            .catch(() => null);
          if (jumpToken.current === token && layout) {
            const source = layoutBoardColumns(layout);
            const chosen = columnById(source, kept.status);
            const criteria = statusCriteria(kept.status, source);
            if (
              chosen.kind !== kept.status &&
              criteria.project_statuses?.length &&
              !(await matches(criteria))
            )
              found.push("status");
          }
        }
        if (jumpToken.current !== token) return;
        if (revisionNow.current === startedAtRevision) {
          hiding = found;
          break;
        }
      }
    } catch {
      // A read that failed says nothing: the filters stay as they were.
    } finally {
      setCheckingFilters((count) => count - 1);
    }
    if (
      hiding.length > 0 &&
      jumpToken.current === token &&
      visit === recall.current &&
      selectedNow.current === reference &&
      JSON.stringify(filtersNow.current) === JSON.stringify(kept)
    ) {
      const shown = { ...kept };
      for (const name of hiding)
        (shown as Record<keyof Filters, unknown>)[name] = NO_FILTERS[name];
      aside.current = { kept, pages: keptPages, shown };
      showFilters(shown);
    }
  }
  /**
   * Show the place a history step names: its scope as it was left, and the
   * ticket that step had open. A ticket that is gone drops out quietly.
   */
  function restore(key: string | null, record: string | null) {
    skipInboxRecall.current = true;
    const target = key ? ticketScopeOf(key) : null;
    if (target && !(key === scopeKey && active)) showScope(target);
    else if (revealing.current && record !== revealing.current) cancelJump();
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
    columnSource,
    statusFilter,
    statusMissing,
    tagGroupSelections: groupChoices,
    types,
    setTypeControlsOpen,
    typeFilter,
    typeFilterActive,
    setTypeFilter,
    statusLayout: {
      ready: layoutReady,
      failure: layoutFailure,
      retry: retryStatusLayout,
    },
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
    githubReadinessFailure,
    sourceCatalogLoading,
    checkSourceCatalogForPage,
    checkedSourceCatalogPage: catalogCheck?.settled ? catalogCheck.page : null,
    readSourceEntries,
    refreshGithubReadiness,
    checkGithubReadiness,
    sourceConnectionsChanged,
    sourceRefresh,
    sourceHealth,
    connectionRefreshes,
    verifiedCredentials,
    sourceHealthReadFailure,
    readSourceHealth,
    refreshSources,
    projects,
    projectsKnown,
    projectsWaiting,
    projectsFailure,
    retryProjects,
    patchProject,
    plans,
    plansKnown,
    plansFailure,
    refreshPlans,
    keepArchivedPlan,
    scopeUnavailable,
    leaveUnavailableScope,
    listKnown,
    filter,
    setFilter,
    query,
    setQuery,
    pages,
    resetPaging,
    showMore,
    loadingMore: ticketListState.loadingMore,
    retryList,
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
    readyCount,
    blockedCount,
    queueCounts: memory?.queueCounts,
    family,
    setFamily,
    trash,
    setTrash,
    tickets,
    counts,
    scopeTotal,
    total,
    canGroupByType,
    groupedByType,
    setGrouping,
    grouped: !trash && !query,
    position,
    positionFor,
    openAdjacent,
    readReviewQueue,
    selected,
    expanded,
    setExpanded,
    enterInbox,
    openExternal,
    recallOpenTicket,
    planView,
    setPlanView,
    planLayout,
    setPlanLayout,
    rememberScroll,
    rememberBoard,
    rememberOverview,
    flowPlace,
    rememberFlow,
    reading,
    boardScroll,
    overviewScroll,
    settleScroll,
    mention,
    clearMention,
    setSelected: walkTo,
    reveal,
    revealReady,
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
    fields,
    fieldChoices,
    setFieldChoices,
    fieldMissing: missingField,
    agents,
    sort: chosenSort,
    sortMissing,
    sortedBy,
    setSort,
    queryError,
    refreshFailed,
  };
}
