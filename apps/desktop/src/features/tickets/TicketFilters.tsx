import {
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentProps,
} from "react";
import {
  CircleDashed,
  CornerDownRight,
  Layers,
  Shapes,
  Tag,
  X,
} from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { FilterChip } from "@/components/ui/badge";
import { Expand } from "@/components/ui/motion";
import { useHeldExpand } from "@/components/ui/use-held-expand";
import { PaneHeaderButton } from "@/components/ui/list-header";
import { StatusDot } from "@/components/ui/status-dot";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  client,
  type StatusCounts,
  type ProjectField,
  type TicketTagGroupFilter,
} from "@/lib/api/client";
import { FieldFilterSub } from "./FieldFilterSub";
import {
  conditionLabel,
  type FieldChoice,
  type TicketFieldCondition,
} from "./field-views";
import type { TicketTagVocabulary } from "@/lib/api/ticket-tag-groups";
import { spring } from "@/lib/motion-tokens";
import {
  builtInBoardColumns,
  columnById,
  type BoardColumnSource,
  type BoardColumnSpec,
} from "./board-columns";
import { statusCountKey } from "@/lib/statuses";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { TicketPicker } from "./TicketPicker";
import {
  useFiltersMenu,
  type BuiltInDimension,
  type Dimension,
  type FiltersMenuState,
} from "./filters-menu";
import "./ticket-filters.css";

type Props = {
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
  tagGroups: TicketTagGroupFilter[];
  setTagGroups: (value: TicketTagGroupFilter[]) => void;
  tagVocabulary:
    | {
        groups: Pick<TicketTagVocabulary["groups"][number], "id" | "name">[];
        tags: Pick<
          TicketTagVocabulary["tags"][number],
          "id" | "name" | "group_id"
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
function dimensions(p: Props, agentName: (id: string) => string | undefined) {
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
    Tags: true,
    Parent: true,
  } satisfies Record<BuiltInDimension, boolean>;
  const planName = (id: string) =>
    p.plans.find((item) => item.id === id)?.name ?? id;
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
  for (const group of p.tagVocabulary?.groups ?? []) {
    const selected = p.tagGroups.find((item) => item.group_id === group.id);
    if (!selected) continue;
    const labels =
      p.tagVocabulary?.tags
        .filter((tag) => selected.tag_ids.includes(tag.id))
        .map((tag) => tag.name) ?? [];
    if (selected.include_empty) labels.push(`no ${group.name.toLowerCase()}`);
    chips.push({
      dimension: groupDimension(group.id),
      label: group.name,
      value: formatTagFilterValues(labels, "or"),
      clear: () => {
        p.setTagGroups(
          p.tagGroups.filter((item) => item.group_id !== group.id),
        );
        p.resetPaging();
      },
    });
  }
  for (const choice of p.fieldChoices) {
    const field = p.fields.find(({ id }) => id === choice.field);
    const missing = p.fieldMissing(choice.field);
    const labels = choice.conditions
      .map((condition) => conditionLabel(field, condition, agentName))
      .filter(Boolean);
    chips.push({
      dimension: `field:${choice.field}`,
      label: field?.name ?? choice.name,
      value: missing
        ? missing.charAt(0).toUpperCase() + missing.slice(1)
        : formatTagFilterValues(labels, "or") || "Option deleted",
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
      value: formatTagFilterValues(tagList, "and"),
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
}: Omit<Props, "fields" | "fieldChoices" | "setFieldChoices" | "fieldMissing"> &
  // Left out by a list that offers no field filters.
  Partial<
    Pick<Props, "fields" | "fieldChoices" | "setFieldChoices" | "fieldMissing">
  >) {
  const p: Props = {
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
function filterAgents({ agents = [] }: Props) {
  return {
    list: agents,
    name: (id: string) => agents.find((agent) => agent.id === id)?.name,
  };
}

function FiltersMenu(
  applied: Props & { menu: FiltersMenuState; filterCount: number },
) {
  const { menu, filterCount } = applied;
  const parentMenu = useRef<HTMLDivElement>(null);
  const current = {
    status: applied.status,
    availability: applied.availability,
    plan: applied.plan,
    tags: applied.tags,
    tagGroups: applied.tagGroups,
    family: applied.family,
    fieldChoices: applied.fieldChoices,
  };
  const [draft, setDraft] = useState(current);
  const [wasOpen, setWasOpen] = useState(menu.open);
  if (menu.open !== wasOpen) {
    setWasOpen(menu.open);
    if (menu.open) setDraft(current);
  }
  const commit = useEffectEvent(() => {
    if (draft.status !== applied.status) applied.setStatus(draft.status);
    if (draft.availability !== applied.availability)
      applied.setAvailability(draft.availability);
    if (draft.plan !== applied.plan) applied.setPlan(draft.plan);
    if (draft.tags !== applied.tags) applied.setTags(draft.tags);
    if (draft.tagGroups !== applied.tagGroups)
      applied.setTagGroups(draft.tagGroups);
    if (draft.family !== applied.family) applied.setFamily(draft.family);
    if (draft.fieldChoices !== applied.fieldChoices)
      applied.setFieldChoices(draft.fieldChoices);
    if (
      Object.keys(draft).some(
        (key) =>
          draft[key as keyof typeof draft] !==
          current[key as keyof typeof current],
      )
    )
      applied.resetPaging();
  });
  const previousOpen = useRef(false);
  useEffect(() => {
    if (previousOpen.current && !menu.open) commit();
    previousOpen.current = menu.open;
  }, [menu.open]);
  function stage<K extends keyof typeof draft>(
    key: K,
    value: (typeof draft)[K],
  ) {
    setDraft((current) => ({ ...current, [key]: value }));
  }
  // Drafts apply only after the picker closes; rows stay in place while choosing.
  const setOpen = menu.setOpen;
  const p = {
    ...applied,
    ...(menu.open ? draft : current),
    statusMissing:
      draft.status === applied.status ? applied.statusMissing : undefined,
    setStatus: (value: string) => stage("status", value),
    setAvailability: (value: string) => stage("availability", value),
    setPlan: (value: string) => stage("plan", value),
    setTags: (value: string) => stage("tags", value),
    setTagGroups: (value: TicketTagGroupFilter[]) => stage("tagGroups", value),
    setFamily: (value: string) => stage("family", value),
    setFieldChoices: (value: FieldChoice[]) => stage("fieldChoices", value),
    resetPaging: () => {},
  };
  const agents = filterAgents(p);
  const { shown, tagList, update } = dimensions(p, agents.name);
  const chooseField = (
    field: ProjectField,
    conditions: TicketFieldCondition[],
  ) => {
    const others = p.fieldChoices.filter((item) => item.field !== field.id);
    p.setFieldChoices(
      conditions.length
        ? [...others, { field: field.id, name: field.name, conditions }]
        : others,
    );
  };
  const [fallbackTags, setFallbackTags] = useState<string[]>([]);
  useEffect(() => {
    if (!menu.open || applied.tagVocabulary?.tags.length) return;
    let active = true;
    void client.searchTags("").then(
      (tags) => {
        if (active) setFallbackTags(tags);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [menu.open, applied.tagVocabulary?.tags.length]);
  const ordinary = applied.tagVocabulary?.tags.length
    ? applied.tagVocabulary.tags
        .filter((tag) => tag.group_id === null)
        .map((tag) => tag.name)
    : fallbackTags;
  // A flat filter stays independently editable after the tag joins a group.
  const allTags = [...new Set([...ordinary, ...tagList])].sort((a, b) =>
    a.localeCompare(b),
  );
  const activePlans = p.plans.filter((item) => !item.archived);
  const archivedPlans = p.plans.filter((item) => item.archived);
  // Per-status totals mean something only while no status narrows them.
  const source = p.columns ?? builtInBoardColumns;
  const statusCount = (column: BoardColumnSpec) =>
    (p.status && !p.statusMissing) || !p.counts
      ? undefined
      : column.unmapped
        ? p.counts[statusCountKey[column.kind]]
        : source.total(p.counts, column);
  const chosen =
    p.status && !p.statusMissing ? columnById(source, p.status) : undefined;
  // Optional kinds stay hidden when their filters have no matches.
  const statusOptions = source.columns.filter(
    (column) => !column.hideWhenEmpty || statusCount(column) !== 0,
  );
  const sub = (dimension: Dimension) => ({
    open: menu.sub === dimension,
    onOpenChange: (open: boolean) => {
      menu.setSub(open ? dimension : menu.sub === dimension ? null : menu.sub);
    },
  });
  const valueMeta = (value: string | undefined) =>
    value ? <span className="filters-menu-value">{value}</span> : null;
  const keepSubmenuOnParentFocus: ComponentProps<
    typeof DropdownMenuSubContent
  >["onFocusOutside"] = (event) => {
    // Radix returns focus to the parent menu as the pointer leaves its trigger.
    // A direct move into a left-opening submenu can reach that focus event
    // before Radix updates its pointer direction. Keep the choices mounted for
    // the following pointerdown; another dimension, Escape or dismissal still
    // closes them through the controlled menu state.
    if (event.target === parentMenu.current) event.preventDefault();
  };
  return (
    <DropdownMenu open={menu.open} onOpenChange={setOpen}>
      <DropdownMenuTrigger asChild>
        <PaneHeaderButton
          icon={<DesktopIcon name="ListFilter" />}
          label="Filters"
          data-ticket-filters-trigger=""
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
      <DropdownMenuContent
        ref={parentMenu}
        align="end"
        data-filters-menu=""
        data-menu-inset="tight"
      >
        {shown.Status && (
          <DropdownMenuSub {...sub("Status")}>
            <DropdownMenuSubTrigger>
              <StatusIcon status={chosen?.kind ?? "Todo"} decorative />
              Status
              {valueMeta(
                chosen ? statusFilterLabel(chosen) : p.statusMissing?.reason,
              )}
            </DropdownMenuSubTrigger>
            <DropdownMenuSubContent
              aria-label="Status"
              onFocusOutside={keepSubmenuOnParentFocus}
            >
              <DropdownMenuRadioGroup
                value={p.status}
                onValueChange={(value) => update(p.setStatus, value)}
              >
                {statusOptions.map((column) => (
                  <DropdownMenuRadioItem key={column.id} value={column.id}>
                    <StatusIcon status={column.kind} decorative />
                    {statusFilterLabel(column)}
                    <MenuCount value={statusCount(column)} />
                  </DropdownMenuRadioItem>
                ))}
              </DropdownMenuRadioGroup>
              {p.status && (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem onSelect={() => update(p.setStatus, "")}>
                    <X aria-hidden="true" />
                    Any status
                  </DropdownMenuItem>
                </>
              )}
            </DropdownMenuSubContent>
          </DropdownMenuSub>
        )}
        {shown.Availability && (
          <DropdownMenuSub {...sub("Availability")}>
            <DropdownMenuSubTrigger>
              <CircleDashed aria-hidden="true" />
              Availability
              {valueMeta(p.availability)}
            </DropdownMenuSubTrigger>
            <DropdownMenuSubContent
              aria-label="Availability"
              onFocusOutside={keepSubmenuOnParentFocus}
            >
              <DropdownMenuRadioGroup
                value={p.availability}
                onValueChange={(value) => update(p.setAvailability, value)}
              >
                <DropdownMenuRadioItem value="Ready">
                  <span className="filters-menu-dot" aria-hidden="true">
                    <StatusDot tone="ready" size={8} />
                  </span>
                  Ready
                </DropdownMenuRadioItem>
                <DropdownMenuRadioItem value="Blocked">
                  <span className="filters-menu-dot" aria-hidden="true">
                    <StatusDot tone="blocked" size={8} />
                  </span>
                  Blocked
                </DropdownMenuRadioItem>
              </DropdownMenuRadioGroup>
              {p.availability && (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    onSelect={() => update(p.setAvailability, "")}
                  >
                    <X aria-hidden="true" />
                    Any availability
                  </DropdownMenuItem>
                </>
              )}
            </DropdownMenuSubContent>
          </DropdownMenuSub>
        )}
        {shown.Plan && (
          <DropdownMenuSub {...sub("Plan")}>
            <DropdownMenuSubTrigger>
              <Layers aria-hidden="true" />
              Plan
              {valueMeta(
                p.plan
                  ? (p.plans.find((item) => item.id === p.plan)?.name ?? "")
                  : undefined,
              )}
            </DropdownMenuSubTrigger>
            <DropdownMenuSubContent
              aria-label="Plan"
              onFocusOutside={keepSubmenuOnParentFocus}
            >
              {p.plans.length === 0 && (
                <DropdownMenuItem disabled>No Plans yet</DropdownMenuItem>
              )}
              <DropdownMenuRadioGroup
                value={p.plan}
                onValueChange={(value) => update(p.setPlan, value)}
              >
                {activePlans.map((item) => (
                  <DropdownMenuRadioItem key={item.id} value={item.id}>
                    <Layers aria-hidden="true" />
                    <span className="truncate">{item.name}</span>
                  </DropdownMenuRadioItem>
                ))}
                {/* Archived Plans come last under their own label (list F-06). */}
                {archivedPlans.length > 0 && (
                  <>
                    {activePlans.length > 0 && <DropdownMenuSeparator />}
                    <DropdownMenuLabel>Archived</DropdownMenuLabel>
                    {archivedPlans.map((item) => (
                      <DropdownMenuRadioItem key={item.id} value={item.id}>
                        <Layers aria-hidden="true" />
                        <span className="truncate">{item.name}</span>
                      </DropdownMenuRadioItem>
                    ))}
                  </>
                )}
              </DropdownMenuRadioGroup>
              {p.plan && (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem onSelect={() => update(p.setPlan, "")}>
                    <X aria-hidden="true" />
                    Any Plan
                  </DropdownMenuItem>
                </>
              )}
            </DropdownMenuSubContent>
          </DropdownMenuSub>
        )}
        {p.tagVocabulary?.groups.map((group) => {
          const tags =
            p.tagVocabulary?.tags.filter((tag) => tag.group_id === group.id) ??
            [];
          const selected = p.tagGroups.find(
            ({ group_id }) => group_id === group.id,
          );
          const count =
            (selected?.tag_ids.length ?? 0) +
            Number(selected?.include_empty ?? false);
          function check(tagId: string | null, checked: boolean) {
            const tagIds = tags
              .filter((tag) =>
                tag.id === tagId ? checked : selected?.tag_ids.includes(tag.id),
              )
              .map((tag) => tag.id);
            const includeEmpty =
              tagId === null ? checked : (selected?.include_empty ?? false);
            const remaining = p.tagGroups.filter(
              (item) => item.group_id !== group.id,
            );
            if (tagIds.length || includeEmpty)
              remaining.push({
                group_id: group.id,
                tag_ids: tagIds,
                include_empty: includeEmpty,
              });
            p.setTagGroups(remaining);
          }
          return (
            <DropdownMenuSub key={group.id} {...sub(groupDimension(group.id))}>
              <DropdownMenuSubTrigger>
                <Shapes aria-hidden="true" />
                <span className="truncate">{group.name}</span>
                {valueMeta(count ? String(count) : undefined)}
              </DropdownMenuSubTrigger>
              <DropdownMenuSubContent
                aria-label={group.name}
                className="max-h-80"
                onFocusOutside={keepSubmenuOnParentFocus}
              >
                {tags.map((tag) => (
                  <DropdownMenuCheckboxItem
                    key={tag.id}
                    checked={selected?.tag_ids.includes(tag.id) ?? false}
                    onCheckedChange={(checked) => check(tag.id, checked)}
                  >
                    <Tag aria-hidden="true" />
                    <span className="truncate">{tag.name}</span>
                  </DropdownMenuCheckboxItem>
                ))}
                {tags.length > 0 && <DropdownMenuSeparator />}
                <DropdownMenuCheckboxItem
                  checked={selected?.include_empty ?? false}
                  onCheckedChange={(checked) => check(null, checked)}
                >
                  <X aria-hidden="true" />
                  <span className="truncate">
                    No {group.name.toLowerCase()}
                  </span>
                </DropdownMenuCheckboxItem>
              </DropdownMenuSubContent>
            </DropdownMenuSub>
          );
        })}
        {p.fields.map((field) => (
          <FieldFilterSub
            key={field.id}
            field={field}
            conditions={
              p.fieldChoices.find((item) => item.field === field.id)
                ?.conditions ?? []
            }
            onChange={(conditions) => chooseField(field, conditions)}
            agents={agents.list}
            sub={sub(`field:${field.id}`)}
            onFocusOutside={keepSubmenuOnParentFocus}
          />
        ))}
        <DropdownMenuSub {...sub("Tags")}>
          <DropdownMenuSubTrigger>
            <Tag aria-hidden="true" />
            Tags
            {valueMeta(tagList.length ? String(tagList.length) : undefined)}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent
            aria-label="Tags"
            className="max-h-80"
            onFocusOutside={keepSubmenuOnParentFocus}
          >
            {allTags.length === 0 && (
              <DropdownMenuItem disabled>No tags yet</DropdownMenuItem>
            )}
            {allTags.map((tag) => (
              <DropdownMenuCheckboxItem
                key={tag}
                checked={tagList.includes(tag)}
                onCheckedChange={(checked) =>
                  update(
                    p.setTags,
                    (checked
                      ? [...tagList, tag]
                      : tagList.filter((item) => item !== tag)
                    ).join(", "),
                  )
                }
              >
                <Tag aria-hidden="true" />
                <span className="truncate">{tag}</span>
              </DropdownMenuCheckboxItem>
            ))}
            {allTags.length > 0 && (
              <>
                <DropdownMenuSeparator />
                <p className="filters-menu-caption">
                  Tickets must have every tag you check.
                </p>
              </>
            )}
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        <DropdownMenuSub {...sub("Parent")}>
          <DropdownMenuSubTrigger>
            <CornerDownRight aria-hidden="true" />
            Parent
            {valueMeta(p.family || undefined)}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent
            aria-label="Parent"
            className="w-80"
            onFocusOutside={keepSubmenuOnParentFocus}
          >
            {/* The picker owns its keys: arrows move its rows and typing
                searches, rather than closing the submenu or jumping rows. */}
            <div
              onKeyDown={(event) => {
                if (event.key !== "Escape" && event.key !== "Tab")
                  event.stopPropagation();
              }}
            >
              <TicketPicker
                label="Parent ticket"
                onPick={(ticket) => {
                  update(p.setFamily, ticket.reference);
                  menu.setOpen(false);
                }}
                caption={(ticket) =>
                  ticket.reference === p.family ? "Current" : undefined
                }
              />
            </div>
            {p.family && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={() => update(p.setFamily, "")}>
                  <X aria-hidden="true" />
                  Any parent
                </DropdownMenuItem>
              </>
            )}
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function MenuCount({ value }: { value: number | undefined }) {
  if (value === undefined) return null;
  return <span className="filters-menu-count">{value}</span>;
}

/**
 * The active filters on one line: a chip per dimension, "+N more" for the
 * ones that do not fit (it opens the menu), then Clear filters. A search is a
 * chip too, so a closed search still shows what narrows the list. The row
 * opens and closes with `Expand`, so the list below glides instead of jumping
 * a row's height; while it closes it still shows the chips it had.
 */
function FilterChips(p: Props & { menu: FiltersMenuState }) {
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
