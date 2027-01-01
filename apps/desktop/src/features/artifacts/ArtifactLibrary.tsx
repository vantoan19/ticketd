import {
  memo,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import { Tooltip } from "@/components/ui/tooltip";
import type {
  ArtifactAttempt,
  ArtifactLibraryAttempt,
} from "@/lib/api/artifact-attempts";
import {
  artifactTypes,
  type ArtifactLibraryEntry,
  type ArtifactLibraryView,
} from "@/lib/api/artifacts";
import { compactAgo, startOfLocalDay } from "@/lib/format";
import { useNowSelector } from "@/lib/use-now";
import { useRead, type PagedState } from "@/lib/workspace-reads";
import {
  artifactFilterValuesRead,
  type ArtifactFilters,
  type ArtifactList,
} from "./artifact-reads";
import { everything } from "./artifacts-place";
import { kindLabel, typeIcons, typeNames } from "./artifact-words";
import { OlderFooter } from "./grouping/OlderFooter";
import { ArtifactThumb } from "./ArtifactThumb";
import { AttemptAge, AttemptLine } from "./writing/AttemptLine";
import { isLongLibrary, librarySections } from "./writing/library-sections";

const views: [ArtifactLibraryView | "projects", string][] = [
  ["all", "All"],
  ["favorites", "Favorites"],
  ["projects", "By project"],
  ["unassigned", "Unassigned"],
  ["archived", "Archived"],
];

function Choice({
  label,
  value,
  options,
  onChange,
  variant,
}: {
  label: string;
  value: string;
  options: [string, string][];
  onChange: (value: string) => void;
  variant: "view" | "filter";
}) {
  const text = options.find(([key]) => key === value)?.[1] ?? label;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button type="button" className={`artifact-pick is-${variant}`}>
          <span className="sr-only">{label}: </span>
          <span className="truncate">
            {value === "" && variant === "filter" ? label : text}
          </span>
          <DesktopIcon name="ChevronDown" size={13} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        <DropdownMenuRadioGroup value={value} onValueChange={onChange}>
          {options.map(([key, name]) => (
            <DropdownMenuRadioItem key={key} value={key}>
              {name}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** A cut name shows in full when its row has the keyboard, too. */
const rowOf = (name: HTMLElement) => name.closest("button");

const EMPTY_ENTRIES: ArtifactLibraryEntry[] = [];

function ArtifactAge({ changedAt }: { changedAt: string }) {
  const age = useNowSelector((now) => compactAgo(changedAt, now) ?? "");
  return <span className="artifact-entry-age">{age}</span>;
}

function ArtifactAgeInline({ changedAt }: { changedAt: string }) {
  return useNowSelector((now) => compactAgo(changedAt, now) ?? "");
}

function LibraryAttemptAge({ attempt }: { attempt: ArtifactAttempt }) {
  const age = useNowSelector((now) =>
    attempt.state === "writing"
      ? ""
      : (compactAgo(attempt.last_activity_at, now) ?? ""),
  );
  return attempt.state === "writing" ? (
    <AttemptAge attempt={attempt} now={0} />
  ) : (
    <span className="artifact-entry-age">{age}</span>
  );
}

const ArtifactLibraryRow = memo(function ArtifactLibraryRow({
  entry,
  attempt,
  gallery,
  tabStop,
  open,
  onOpen,
  onOpenAttempt,
}: {
  entry: ArtifactLibraryEntry | null;
  attempt: ArtifactAttempt | null;
  gallery: boolean;
  tabStop: boolean;
  open: boolean;
  onOpen: (id: string) => void;
  onOpenAttempt: (id: string) => void;
}) {
  const type = entry?.artifact_type ?? attempt!.artifact_type;
  const title = entry?.title ?? attempt!.title;
  return (
    <button
      type="button"
      className="artifact-entry"
      tabIndex={tabStop ? 0 : -1}
      aria-current={open ? "true" : undefined}
      onClick={() => (entry ? onOpen(entry.id) : onOpenAttempt(attempt!.id))}
    >
      <ArtifactThumb
        type={type}
        thumbnail={entry?.thumbnail ?? null}
        primary={entry?.primary_filename}
        version={
          entry
            ? {
                artifactId: entry.id,
                versionId: entry.current_version_id,
                member: entry.primary,
              }
            : undefined
        }
      />
      <span className="artifact-entry-text">
        <span className="artifact-entry-head">
          <Tooltip overflowOnly content={title} focusTarget={rowOf}>
            <span className="artifact-entry-title">{title}</span>
          </Tooltip>
          {entry?.favorite && (
            <DesktopIcon name="Star" size={12} label="Favorite" />
          )}
          {attempt ? (
            <LibraryAttemptAge attempt={attempt} />
          ) : entry ? (
            <ArtifactAge changedAt={entry.changed_at} />
          ) : null}
        </span>
        {attempt ? (
          <AttemptLine attempt={attempt} current={entry?.number ?? null} />
        ) : (
          <span className="artifact-entry-meta">
            {kindLabel(type, entry!.primary_filename)} · v{entry!.number} ·{" "}
            {gallery ? (
              <ArtifactAgeInline changedAt={entry!.changed_at} />
            ) : (
              (entry!.plans[0]?.name ?? entry!.author ?? "You")
            )}
          </span>
        )}
      </span>
    </button>
  );
});

export function ArtifactLibrary({
  list,
  attempts,
  filters,
  byProject,
  gallery,
  selected,
  selectedAttempt,
  onOpenAttempt,
  onFilters,
  onByProject,
  onGallery,
  onAdd,
  onNewDesign,
  onOpen,
  scrollRef,
}: {
  list: PagedState<ArtifactList>;
  /** What is being written or was left unfinished, among what matches. */
  attempts: ArtifactLibraryAttempt[];
  filters: ArtifactFilters;
  byProject: boolean;
  gallery: boolean;
  selected: string | null;
  /** An open attempt that has no Artifact yet. */
  selectedAttempt: string | null;
  onOpenAttempt: (id: string) => void;
  onFilters: (filters: ArtifactFilters) => void;
  onByProject: (byProject: boolean) => void;
  onGallery: () => void;
  onAdd: () => void;
  onNewDesign: () => void;
  onOpen: (id: string) => void;
  /** Where the list is scrolled to, kept while it is away. */
  scrollRef: RefObject<number>;
}) {
  const today = useNowSelector((now) => startOfLocalDay(new Date(now)));
  const [filtering, setFiltering] = useState(false);
  const entries = list.value?.entries ?? EMPTY_ENTRIES;
  const created = attempts.filter((each) => !each.entry).length;
  const total = (list.value?.total ?? 0) + created;
  const { more, showMore, loadingMore } = list;
  const hasMore = Boolean(more);
  const grouped = useMemo(
    () =>
      librarySections({
        entries,
        attempts,
        byProject,
        total,
        more: hasMore,
        now: today,
      }),
    [entries, attempts, byProject, total, hasMore, today],
  );
  const rows = useMemo(
    () => grouped.flatMap((section) => section.rows),
    [grouped],
  );
  const filtered =
    filters.types.length > 0 ||
    filters.tags.length > 0 ||
    filters.author !== null ||
    filters.ticket_id !== null ||
    filters.plan_id !== null ||
    filters.changed_since !== null ||
    filters.changed_until !== null;
  const sentinel = useRef<HTMLDivElement>(null);
  // The list comes back where it was, after the whole window had its place.
  const ledger = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (ledger.current) ledger.current.scrollTop = scrollRef.current;
  }, [scrollRef]);
  useEffect(() => {
    const element = sentinel.current;
    if (!element || !more || loadingMore) return;
    if (typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(([entry]) => {
      if (entry?.isIntersecting) showMore();
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [more, loadingMore, showMore, gallery]);
  const chosen = selectedAttempt ?? selected;
  const current = rows.some((row) => row.key === chosen)
    ? chosen
    : rows[0]?.key;
  const values = useRead(artifactFilterValuesRead, null).value;
  const authors: [string, string][] = [
    ...(values?.by_person ? [["person", "You"] as [string, string]] : []),
    ...(values?.authors ?? []).map(
      (name) => [`agent:${name}`, name] as [string, string],
    ),
  ];
  const tags = values?.tags ?? [];
  const updated =
    filters.changed_since === null
      ? filters.changed_until === null
        ? ""
        : "earlier"
      : "today";
  return (
    <section className="artifacts-library" aria-labelledby="artifacts-title">
      <PaneHeader
        title="Artifacts"
        titleId="artifacts-title"
        count={list.value && <span className="artifacts-count">{total}</span>}
        actions={
          <>
            <IconButton
              label={gallery ? "List view" : "Gallery view"}
              onClick={onGallery}
            >
              <DesktopIcon name={gallery ? "List" : "LayoutGrid"} />
            </IconButton>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <IconButton label="Add Artifact">
                  <DesktopIcon name="Plus" />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent
                align="start"
                rowRadius="segment"
                className="w-51.5"
              >
                <DropdownMenuItem onSelect={onNewDesign}>
                  <DesktopIcon name={typeIcons.design} size="inherit" />
                  New Design
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={onAdd}>
                  <DesktopIcon name="FilePlus2" size="inherit" />
                  Add files…
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </>
        }
      />
      <div className="artifacts-tools">
        <div
          className="artifacts-search"
          data-filtered={byProject || filters.view !== "all" || undefined}
        >
          <Choice
            variant="view"
            label="Library view"
            value={byProject ? "projects" : filters.view}
            options={views}
            onChange={(value) => {
              onByProject(value === "projects");
              onFilters({
                ...filters,
                view:
                  value === "projects" ? "all" : (value as ArtifactLibraryView),
              });
            }}
          />
          <span className="artifacts-search-rule" />
          <DesktopIcon name="Search" size={14} />
          <input
            type="search"
            aria-label="Search Artifacts"
            placeholder="Search Artifacts"
            value={filters.text}
            onChange={(event) =>
              onFilters({ ...filters, text: event.target.value })
            }
            onKeyDown={(event) => {
              if (event.key !== "Escape") return;
              event.stopPropagation();
              if (filters.text) onFilters({ ...filters, text: "" });
              else event.currentTarget.blur();
            }}
          />
          {filters.text && (
            <IconButton
              label="Clear search"
              size="icon-compact"
              onClick={() => onFilters({ ...filters, text: "" })}
            >
              <DesktopIcon name="X" />
            </IconButton>
          )}
        </div>
        <span className="artifacts-filter">
          <IconButton
            label="Filter Artifacts"
            size="icon-compact"
            aria-expanded={filtering || filtered}
            onClick={() => setFiltering((open) => !open)}
          >
            <DesktopIcon name="ListFilter" />
          </IconButton>
        </span>
      </div>
      {(filtering || filtered) && (
        <div className="artifacts-filters">
          <Choice
            variant="filter"
            label="Type"
            value={filters.types[0] ?? ""}
            options={[
              ["", "All types"],
              ...artifactTypes.map(
                (type) => [type, typeNames[type]] as [string, string],
              ),
            ]}
            onChange={(type) =>
              onFilters({
                ...filters,
                types: type ? [type as (typeof artifactTypes)[number]] : [],
              })
            }
          />
          <Choice
            variant="filter"
            label="Tag"
            value={filters.tags[0] ?? ""}
            options={[
              ["", "Tag"],
              ...tags.map((tag) => [tag, tag] as [string, string]),
            ]}
            onChange={(tag) =>
              onFilters({ ...filters, tags: tag ? [tag] : [] })
            }
          />
          <Choice
            variant="filter"
            label="Author"
            value={
              filters.author === null
                ? ""
                : filters.author === ""
                  ? "person"
                  : `agent:${filters.author}`
            }
            options={[["", "Author"], ...authors]}
            onChange={(author) =>
              onFilters({
                ...filters,
                author:
                  author === ""
                    ? null
                    : author === "person"
                      ? ""
                      : author.slice("agent:".length),
              })
            }
          />
          <Choice
            variant="filter"
            label="Ticket"
            value={filters.ticket_id ?? ""}
            options={[
              ["", "Ticket"],
              ...(values?.tickets ?? []).map(
                (ticket) => [ticket.id, ticket.reference] as [string, string],
              ),
            ]}
            onChange={(ticket) =>
              onFilters({ ...filters, ticket_id: ticket || null })
            }
          />
          <Choice
            variant="filter"
            label="Updated"
            value={updated}
            options={[
              ["", "Updated"],
              ["today", "Today"],
              ["earlier", "Earlier"],
            ]}
            onChange={(value) =>
              onFilters({
                ...filters,
                changed_since:
                  value === "today" ? new Date(today).toISOString() : null,
                changed_until:
                  value === "earlier"
                    ? new Date(today - 1).toISOString()
                    : null,
              })
            }
          />
          <Choice
            variant="filter"
            label="Plan"
            value={filters.plan_id ?? ""}
            options={[
              ["", "Plan"],
              ...(values?.plans ?? []).map(
                (plan) => [plan.id, plan.name] as [string, string],
              ),
            ]}
            onChange={(plan) =>
              onFilters({ ...filters, plan_id: plan || null })
            }
          />
          <Button
            variant="link"
            size="inline"
            onClick={() => {
              onByProject(false);
              setFiltering(false);
              onFilters(everything);
            }}
          >
            Clear
          </Button>
        </div>
      )}
      {/* New for each view: a kept row height of one is wrong in the other. */}
      <div
        key={gallery ? "gallery" : "list"}
        ref={ledger}
        onScroll={(event) => {
          scrollRef.current = event.currentTarget.scrollTop;
        }}
        className="artifacts-ledger"
        data-gallery={gallery || undefined}
        data-long={isLongLibrary(total) || undefined}
        onKeyDown={(event) => {
          if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
          const rows = [
            ...event.currentTarget.querySelectorAll<HTMLElement>(
              ".artifact-entry",
            ),
          ];
          const at = rows.indexOf(document.activeElement as HTMLElement);
          const next = rows[at + (event.key === "ArrowDown" ? 1 : -1)];
          if (at < 0 || !next) return;
          event.preventDefault();
          next.focus();
        }}
      >
        {list.failure && !list.value && (
          <FailureState failure={list.failure} onRetry={list.retry} />
        )}
        {list.value && rows.length === 0 && (
          <div className="artifacts-empty">
            <DesktopIcon name="Search" size={24} />
            <b>{filters.text ? "No matches" : "Nothing here yet"}</b>
            {(filters.text || filtered || filters.view !== "all") && (
              <Button
                variant="outline"
                size="compact"
                onClick={() => {
                  onByProject(false);
                  onFilters(everything);
                }}
              >
                See all artifacts
              </Button>
            )}
          </div>
        )}
        {grouped.map(({ name, rows, count }) => (
          <div key={name} className="artifacts-group">
            <h2 className="artifacts-day">
              {name}
              {count !== undefined && (
                <span className="artifacts-count">{count}</span>
              )}
            </h2>
            {rows.map(({ key, entry, attempt }) => {
              const open = !entry
                ? selectedAttempt === attempt!.id
                : !selectedAttempt && entry.id === selected;
              return (
                <ArtifactLibraryRow
                  key={key}
                  entry={entry}
                  attempt={attempt}
                  gallery={gallery}
                  tabStop={key === current}
                  open={open}
                  onOpen={onOpen}
                  onOpenAttempt={onOpenAttempt}
                />
              );
            })}
          </div>
        ))}
        {more && (
          <div ref={sentinel} className="artifacts-more">
            <Button
              variant="ghost"
              size="compact"
              busy={loadingMore}
              onClick={showMore}
            >
              Show more
            </Button>
          </div>
        )}
      </div>
      <OlderFooter onOpen={onOpen} />
    </section>
  );
}
