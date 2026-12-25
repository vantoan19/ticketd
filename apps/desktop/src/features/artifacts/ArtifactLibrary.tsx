import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import {
  artifactTypes,
  type ArtifactLibraryEntry,
  type ArtifactLibraryView,
} from "@/lib/api/artifacts";
import { compactAgo, startOfLocalDay } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { useRead, type PagedState } from "@/lib/workspace-reads";
import {
  artifactFilterValuesRead,
  type ArtifactFilters,
  type ArtifactList,
} from "./artifact-reads";
import { everything } from "./artifacts-place";
import { kindLabel, typeNames } from "./artifact-words";
import { OlderFooter } from "./grouping/OlderFooter";
import { ArtifactThumb } from "./ArtifactThumb";

const views: [ArtifactLibraryView | "projects", string][] = [
  ["all", "All"],
  ["favorites", "Favorites"],
  ["projects", "By project"],
  ["unassigned", "Unassigned"],
  ["archived", "Archived"],
];

type Section = [string, ArtifactLibraryEntry[]];

function sections(
  entries: ArtifactLibraryEntry[],
  byProject: boolean,
  now: number,
): Section[] {
  const today = startOfLocalDay(new Date(now));
  const groups = new Map<string, ArtifactLibraryEntry[]>();
  for (const entry of entries) {
    const name = byProject
      ? (entry.projects[0]?.name ?? "No project")
      : new Date(entry.changed_at).getTime() >= today
        ? "Today"
        : "Earlier";
    groups.set(name, [...(groups.get(name) ?? []), entry]);
  }
  return [...groups];
}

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
          {value === "" && variant === "filter" ? label : text}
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

export function ArtifactLibrary({
  list,
  filters,
  byProject,
  gallery,
  selected,
  onFilters,
  onByProject,
  onGallery,
  onAdd,
  onOpen,
}: {
  list: PagedState<ArtifactList>;
  filters: ArtifactFilters;
  byProject: boolean;
  gallery: boolean;
  selected: string | null;
  onFilters: (filters: ArtifactFilters) => void;
  onByProject: (byProject: boolean) => void;
  onGallery: () => void;
  onAdd: () => void;
  onOpen: (id: string) => void;
}) {
  const now = useNow();
  const [filtering, setFiltering] = useState(false);
  const entries = list.value?.entries ?? [];
  const grouped = sections(entries, byProject, now);
  const filtered =
    filters.types.length > 0 ||
    filters.tags.length > 0 ||
    filters.author !== null ||
    filters.ticket_id !== null ||
    filters.plan_id !== null ||
    filters.changed_since !== null ||
    filters.changed_until !== null;
  const { more, showMore, loadingMore } = list;
  const sentinel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const element = sentinel.current;
    if (!element || !more || loadingMore) return;
    if (typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(([entry]) => {
      if (entry?.isIntersecting) showMore();
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [more, loadingMore, showMore]);
  const current = entries.some((entry) => entry.id === selected)
    ? selected
    : entries[0]?.id;
  const values = useRead(artifactFilterValuesRead, null).value;
  const authors: [string, string][] = [
    ...(values?.by_person ? [["person", "You"] as [string, string]] : []),
    ...(values?.authors ?? []).map(
      (name) => [`agent:${name}`, name] as [string, string],
    ),
  ];
  const tags = values?.tags ?? [];
  const today = startOfLocalDay(new Date(now));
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
        count={
          list.value && (
            <span className="artifacts-count">{list.value.total}</span>
          )
        }
        actions={
          <>
            <IconButton
              label={gallery ? "List view" : "Gallery view"}
              onClick={onGallery}
            >
              <DesktopIcon name={gallery ? "List" : "LayoutGrid"} />
            </IconButton>
            <IconButton label="Add Artifact" onClick={onAdd}>
              <DesktopIcon name="Plus" />
            </IconButton>
          </>
        }
      />
      <div className="artifacts-tools">
        <div className="artifacts-search">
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
      <div
        className="artifacts-ledger"
        data-gallery={gallery || undefined}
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
        {list.value && entries.length === 0 && (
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
        {grouped.map(([name, rows]) => (
          <div key={name} className="artifacts-group">
            <h2 className="artifacts-day">{name}</h2>
            {rows.map((entry) => {
              const age = compactAgo(entry.changed_at, now) ?? "";
              const kind = kindLabel(
                entry.artifact_type,
                entry.primary_filename,
              );
              const place = entry.plans[0]?.name ?? entry.author ?? "You";
              return (
                <button
                  key={entry.id}
                  type="button"
                  className="artifact-entry"
                  tabIndex={entry.id === current ? 0 : -1}
                  aria-current={entry.id === selected ? "true" : undefined}
                  onClick={() => onOpen(entry.id)}
                >
                  <ArtifactThumb
                    type={entry.artifact_type}
                    thumbnail={entry.thumbnail}
                    primary={entry.primary_filename}
                    deck={{
                      artifactId: entry.id,
                      versionId: entry.current_version_id,
                      member: entry.primary,
                    }}
                  />
                  <span className="artifact-entry-text">
                    <span className="artifact-entry-head">
                      <span className="artifact-entry-title">
                        {entry.title}
                      </span>
                      {entry.favorite && (
                        <DesktopIcon name="Star" size={12} label="Favorite" />
                      )}
                      <span className="artifact-entry-age">{age}</span>
                    </span>
                    <span className="artifact-entry-meta">
                      {kind} · v{entry.number} · {gallery ? age : place}
                    </span>
                  </span>
                </button>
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
