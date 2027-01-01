import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { lazyView } from "@/app/lazy-view";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { FilterChip } from "@/components/ui/badge";
import { Expand } from "@/components/ui/motion";
import { useHeldExpand } from "@/components/ui/use-held-expand";
import { PaneHeaderButton } from "@/components/ui/list-header";
import {
  DropdownMenu,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useVisited } from "@/hooks/use-visited";
import type {
  StatusCounts,
  ProjectField,
  TicketTagGroupFilter,
  TicketTypeFilter,
} from "@/lib/api/client";
import type { TicketTypeRef } from "@/lib/api/ticket-type-ref";
import { AGENT, conditionLabel, type FieldChoice } from "./field-views";
import type { TicketTagVocabulary } from "@/lib/api/ticket-tag-groups";
import { spring } from "@/lib/motion-tokens";
import {
  builtInBoardColumns,
  columnById,
  type BoardColumnSource,
  type BoardColumnSpec,
} from "./board-columns";
import {
  useFiltersMenu,
  type BuiltInDimension,
  type Dimension,
  type FiltersMenuState,
} from "./filters-menu";
import "./ticket-filters.css";

const LazyTicketFiltersMenuContent = lazyView(() =>
  import("./TicketFiltersMenuContent").then(
    (module) => module.TicketFiltersMenuContent,
  ),
);

export type TicketFiltersProps = {
  part?: "controls" | "chips";
  query: string;
  setQuery: (value: string) => void;
  plan: string;
  setPlan: (value: string) => void;
  status: string;
  statusMissing?: { name: string; reason: string } | undefined;
  setStatus: (value: string) => void;
  tags: string;
  setTags: (value: string) => void;
  types?: readonly TicketTypeRef[] | undefined;
  onOpenChange?: ((open: boolean) => void) | undefined;
  typeFilter?: TicketTypeFilter | undefined;
  setTypeFilter?: (value: TicketTypeFilter | undefined) => void;
  tagGroups: TicketTagGroupFilter[];
  setTagGroups: (value: TicketTagGroupFilter[]) => void;
  tagVocabulary:
    | {
        groups: Pick<TicketTagVocabulary["groups"][number], "id" | "name">[];
        tags: Pick<
          TicketTagVocabulary["tags"][number],
          "id" | "name" | "group_id" | "converted_to_type"
        >[];
      }
    | undefined;
  availability: string;
  setAvailability: (value: string) => void;
  family: string;
  setFamily: (value: string) => void;
  /** The fields the list in view can be filtered by. */
  fields: ProjectField[];
  fieldChoices: FieldChoice[];
  setFieldChoices: (value: FieldChoice[]) => void;
  /** Why a chosen field filters nothing here, or null when it does. */
  fieldMissing: (id: string) => string | null;
  /** The saved Agents, where the list can filter by them. */
  agents?: { id: string; name: string; avatar: string }[] | undefined;
  plans: { id: string; name: string; archived: boolean }[];
  /** Starts the list again at its first page. */
  resetPaging: () => void;
  navigation: {
    kind: "all" | "ready" | "progress" | "trash";
    project: string;
    plan: string;
  };
  /** Clears the filter dimensions only; the search and source tabs stay. */
  clearFilters: () => void;
  /** Name of the scope the list shows, for the search placeholder. */
  scopeName: string;
  /** Tickets matching now, and what the scope holds before narrowing. */
  total: number;
  scopeTotal: number | null;
  /** Per-status totals of the current result, for the Status submenu. */
  counts?: StatusCounts | null;
  /** The statuses on offer: the kinds, or the chosen Project's own. */
  columns?: BoardColumnSource;
  /**
   * The menu's open state and its open submenu, shared by the header's
   * trigger and the chip row (a chip reopens its own submenu).
   */
  menu?: FiltersMenuState;
};

function formatTagFilterValues(values: string[], conjunction: "and" | "or") {
  const last = values.at(-1) ?? "";
  if (values.length < 2) return last;
  return `${values.slice(0, -1).join(", ")} ${conjunction} ${last}`;
}
const groupDimension = (id: string): Dimension => `tag-group:${id}`;

function statusFilterLabel(column: BoardColumnSpec) {
  return column.unmapped ? `${column.name} (all statuses)` : column.name;
}

/** Which dimensions apply in this view, and the value each has now. */
function dimensions(
  p: TicketFiltersProps,
  agentName: (id: string) => string | undefined,
) {
  const tagList = p.tags
    .split(",")
    .map((tag) => tag.trim())
    .filter(Boolean);
  const update = (setter: (value: string) => void, value: string) => {
    setter(value);
    p.resetPaging();
  };
  const shown = {
    // The In progress view is a status; the Ready view is an availability; a
    // Plan's own list is that Plan. Their dimension would only repeat it.
    Status: p.navigation.kind !== "progress",
    Availability: p.navigation.kind !== "ready",
    Plan: !p.navigation.plan,
    Type: Boolean(p.types?.length || p.typeFilter),
    Tags: true,
    Parent: true,
  } satisfies Record<BuiltInDimension, boolean>;
  const planName = (id: string) =>
    p.plans.find((item) => item.id === id)?.name ?? "Deleted";
  const chips: {
    dimension: Dimension;
    label?: string;
    value: string;
    clear: () => void;
  }[] = [];
  if (shown.Status && p.status)
    chips.push({
      dimension: "Status",
      ...(p.statusMissing && { label: p.statusMissing.name }),
      value:
        p.statusMissing?.reason ??
        statusFilterLabel(
          columnById(p.columns ?? builtInBoardColumns, p.status),
        ),
      clear: () => update(p.setStatus, ""),
    });
  if (shown.Availability && p.availability)
    chips.push({
      dimension: "Availability",
      value: p.availability,
      clear: () => update(p.setAvailability, ""),
    });
  if (shown.Plan && p.plan)
    chips.push({
      dimension: "Plan",
      value: planName(p.plan),
      clear: () => update(p.setPlan, ""),
    });
  if (p.typeFilter) {
    const labels = p.typeFilter.ids.map(
      (id) =>
        p.types?.find((type) => type.id === id)?.name ??
        (p.types ? "Deleted" : "Saved type"),
    );
    if (p.typeFilter.include_empty)
      labels.push(labels.length ? "no type" : "No type");
    chips.push({
      dimension: "Type",
      value: formatTagFilterValues([...new Set(labels)], "or"),
      clear: () => {
        p.setTypeFilter?.(undefined);
        p.resetPaging();
      },
    });
  }
  for (const selected of p.tagGroups) {
    const group = p.tagVocabulary?.groups.find(
      ({ id }) => id === selected.group_id,
    );
    const labels = selected.tag_ids.map(
      (id) =>
        p.tagVocabulary?.tags.find(
          (tag) => tag.id === id && tag.group_id === selected.group_id,
        )?.name ?? "Deleted",
    );
    if (selected.include_empty && group)
      labels.push(`no ${group.name.toLowerCase()}`);
    chips.push({
      dimension: groupDimension(selected.group_id),
      label:
        group?.name === "Type" && shown.Type
          ? "Type tags"
          : (group?.name ?? "Tags"),
      value: formatTagFilterValues([...new Set(labels)], "or") || "Deleted",
      clear: () => {
        p.setTagGroups(
          p.tagGroups.filter((item) => item.group_id !== selected.group_id),
        );
        p.resetPaging();
      },
    });
  }
  for (const choice of p.fieldChoices) {
    const field = p.fields.find(({ id }) => id === choice.field);
    const missing = p.fieldMissing(choice.field);
    const type = choice.field === AGENT ? "agent" : field?.type;
    const labels = choice.conditions.map(
      (condition) =>
        conditionLabel(field, condition, agentName, type) || "Deleted",
    );
    chips.push({
      dimension: `field:${choice.field}`,
      label: field?.name ?? choice.name,
      value: missing
        ? missing.charAt(0).toUpperCase() + missing.slice(1)
        : formatTagFilterValues([...new Set(labels)], "or") || "Deleted",
      clear: () => {
        p.setFieldChoices(
          p.fieldChoices.filter((item) => item.field !== choice.field),
        );
        p.resetPaging();
      },
    });
  }
  // One chip for all ordinary tag choices (list F-08).
  if (tagList.length)
    chips.push({
      dimension: "Tags",
      value: formatTagFilterValues(
        [
          ...new Set(
            tagList.map((name) =>
              !p.tagVocabulary ||
              p.tagVocabulary.tags.some((tag) => tag.name === name)
                ? name
                : "Deleted",
            ),
          ),
        ],
        "and",
      ),
      clear: () => update(p.setTags, ""),
    });
  if (p.family)
    chips.push({
      dimension: "Parent",
      value: p.family,
      clear: () => update(p.setFamily, ""),
    });
  return { shown, chips, tagList, update };
}

/**
 * Filter controls for a ticket list (DESIGN.md section 6, S3).
 *
 * - `controls`: the header's Filters menu: one submenu per dimension built from menu rows with icons,
 *   a trailing check on the current value and counts where they are cheap.
 *   It opens below its trigger inside the list pane, never over the open
 *   ticket, and with focus on its first row.
 * - `chips`: one chip per active dimension on one line under the header
 *   ("Status  In review ×", "Tags  board, ui ×"), "+2 more" when they do not
 *   fit, then "Clear filters", which clears the filters and nothing else.
 *   Clicking a chip reopens its submenu.
 */
export function TicketFilters({
  fields = [],
  fieldChoices = [],
  setFieldChoices = () => {},
  fieldMissing = () => null,
  ...rest
}: Omit<
  TicketFiltersProps,
  "fields" | "fieldChoices" | "setFieldChoices" | "fieldMissing"
> &
  // Left out by a list that offers no field filters.
  Partial<
    Pick<
      TicketFiltersProps,
      "fields" | "fieldChoices" | "setFieldChoices" | "fieldMissing"
    >
  >) {
  const p: TicketFiltersProps = {
    ...rest,
    fields,
    fieldChoices,
    setFieldChoices,
    fieldMissing,
  };
  const own = useFiltersMenu();
  const menu = p.menu ?? own;
  const agents = filterAgents(p);
  const { chips } = dimensions(p, agents.name);
  if (p.part === "chips") return <FilterChips {...p} menu={menu} />;
  return (
    <span className="list-controls">
      <FiltersMenu {...p} menu={menu} filterCount={chips.length} />
      {p.part !== "controls" && <FilterChips {...p} menu={menu} />}
    </span>
  );
}

/** The saved Agents, and an Agent's name by its ID. */
function filterAgents({ agents = [] }: TicketFiltersProps) {
  return {
    list: agents,
    name: (id: string) => agents.find((agent) => agent.id === id)?.name,
  };
}

function FiltersMenu(
  applied: TicketFiltersProps & { menu: FiltersMenuState; filterCount: number },
) {
  const { menu, filterCount } = applied;
  const opened = useVisited(menu.open);
  const preloadMenu = () => {
    void LazyTicketFiltersMenuContent.preload({ speculative: true }).catch(
      () => {},
    );
  };
  return (
    <DropdownMenu
      open={menu.open}
      onOpenChange={(open) => {
        applied.onOpenChange?.(open);
        menu.setOpen(open);
      }}
    >
      <DropdownMenuTrigger asChild>
        <PaneHeaderButton
          icon={<DesktopIcon name="ListFilter" />}
          label="Filters"
          data-ticket-filters-trigger=""
          onPointerEnter={preloadMenu}
          onFocus={preloadMenu}
          aria-label={
            filterCount ? `Filters, ${filterCount} active` : "Filters"
          }
        >
          {filterCount > 0 && (
            <>
              {" "}
              <Count aria-hidden="true">{filterCount}</Count>
            </>
          )}
        </PaneHeaderButton>
      </DropdownMenuTrigger>
      {opened && <LazyTicketFiltersMenuContent {...applied} />}
    </DropdownMenu>
  );
}

/**
 * The active filters on one line: a chip per dimension, "+N more" for the
 * ones that do not fit (it opens the menu), then Clear filters. A search is a
 * chip too, so a closed search still shows what narrows the list. The row
 * opens and closes with `Expand`, so the list below glides instead of jumping
 * a row's height; while it closes it still shows the chips it had.
 */
function FilterChips(p: TicketFiltersProps & { menu: FiltersMenuState }) {
  const agents = filterAgents(p);
  const { chips } = dimensions(p, agents.name);
  const query = p.query.trim();
  const current: (Omit<(typeof chips)[number], "dimension"> & {
    dimension: Dimension | "Search";
  })[] = [
    ...(query
      ? [
          {
            dimension: "Search" as const,
            value: query,
            clear: () => {
              p.setQuery("");
              p.resetPaging();
            },
          },
        ]
      : []),
    ...chips,
  ];
  const open = current.length > 0;
  // The row mounts closed and opens a frame later: applying a filter redraws
  // the list in this same task, and a row opening in that frame is late on its
  // own clock and arrives already most of the way open (a 44px jump).
  const { expanded } = useHeldExpand(open);
  // The chips last shown, kept while the row closes and until it is gone.
  const [held, setHeld] = useState(current);
  if (open && held !== current && !sameChips(held, current)) setHeld(current);
  const all = open ? current : held;
  useEffect(() => {
    if (open || held.length === 0) return;
    const timer = setTimeout(
      () => setHeld([]),
      spring("smooth").duration * 1000,
    );
    return () => clearTimeout(timer);
  }, [open, held]);
  const row = useRef<HTMLDivElement>(null);
  const [fits, setFits] = useState(all.length);
  const key = all
    .map((chip) => `${chip.dimension}:${chip.label ?? ""}:${chip.value}`)
    .join("|");
  // Measure with every chip drawn, then hide from the end whatever overflows,
  // keeping room for "+N more" and Clear filters. Chips never wrap (list F-08).
  useLayoutEffect(() => {
    const element = row.current;
    if (!element) return;
    const measure = () => {
      const items = [
        ...element.querySelectorAll<HTMLElement>("[data-filter-chip]"),
      ];
      const tail = element.querySelector<HTMLElement>("[data-filter-tail]");
      const style = getComputedStyle(element);
      const gap = parseFloat(style.columnGap) || 0;
      const room =
        element.clientWidth -
        (parseFloat(style.paddingLeft) || 0) -
        (parseFloat(style.paddingRight) || 0) -
        (tail ? tail.getBoundingClientRect().width + gap : 0);

      // Flex shrinking can make unreadable chips appear to fit.
      element.setAttribute("data-measuring", "");
      const widths = items.map((item) => item.getBoundingClientRect().width);
      element.removeAttribute("data-measuring");

      const fullWidth =
        widths.reduce((total, width) => total + width, 0) +
        gap * Math.max(0, widths.length - 1);
      if (widths.length === all.length && fullWidth <= room) {
        setFits(all.length);
        return;
      }

      // Reserve room for "+N more" and its gap.
      let remaining = room - 72;
      let count = 0;
      for (const width of widths) {
        if (width > remaining) break;
        remaining -= width + gap;
        count += 1;
      }
      setFits(Math.max(1, count));
    };
    setFits(all.length);
    const frame = requestAnimationFrame(measure);
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => {
            setFits(all.length);
            requestAnimationFrame(measure);
          });
    observer?.observe(element);
    return () => {
      cancelAnimationFrame(frame);
      observer?.disconnect();
    };
  }, [key, all.length]);
  const hidden = all.length - fits;
  function returnToFilters() {
    row.current
      ?.closest(".ticket-list")
      ?.querySelector<HTMLButtonElement>('button[aria-label^="Filters"]')
      ?.focus({ preventScroll: true });
  }
  return (
    <Expand open={expanded}>
      {all.length > 0 && (
        <div
          ref={row}
          className="filter-chips"
          // A closing row is on its way out: not a landmark to reach, and not
          // there for assistive technology (Expand also makes it inert).
          aria-label={open ? "Active filters" : undefined}
          aria-hidden={open ? undefined : true}
        >
          {all.slice(0, fits).map((chip) => (
            <span key={chip.dimension} data-filter-chip="">
              <FilterChip
                dimension={chip.label ?? chip.dimension}
                value={chip.value}
                removeLabel={
                  chip.dimension === "Search"
                    ? `Remove Search: ${chip.value}`
                    : `Remove ${chip.label ?? chip.dimension} filter`
                }
                onRemove={() => {
                  returnToFilters();
                  chip.clear();
                }}
                {...(chip.dimension !== "Search" && {
                  onEdit: () => {
                    p.menu.setOpen(true);
                    p.menu.setSub(chip.dimension as Dimension);
                  },
                })}
              />
            </span>
          ))}
          {hidden > 0 && (
            <Button
              variant="ghost"
              size="sm"
              aria-label={`${hidden} more ${hidden === 1 ? "filter" : "filters"}`}
              onClick={() => p.menu.setOpen(true)}
            >
              +{hidden} more
            </Button>
          )}
          {all.some((chip) => chip.dimension !== "Search") && (
            <span data-filter-tail="" className="filter-chips-tail">
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  returnToFilters();
                  p.clearFilters();
                }}
              >
                Clear filters
              </Button>
            </span>
          )}
        </div>
      )}
    </Expand>
  );
}

/** Whether two rows of chips say the same thing (their closures are new each render). */
function sameChips(
  a: { dimension: string; label?: string; value: string }[],
  b: { dimension: string; label?: string; value: string }[],
) {
  return (
    a.length === b.length &&
    a.every(
      (chip, index) =>
        chip.dimension === b[index]?.dimension &&
        chip.label === b[index]?.label &&
        chip.value === b[index]?.value,
    )
  );
}
