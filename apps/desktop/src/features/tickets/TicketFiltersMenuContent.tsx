import {
  useEffect,
  useEffectEvent,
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
import { StatusDot } from "@/components/ui/status-dot";
import {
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
} from "@/components/ui/dropdown-menu";
import {
  client,
  type ProjectField,
  type TicketTagGroupFilter,
  type TicketTypeFilter,
} from "@/lib/api/client";
import { TypeFilterSub } from "./TypeFilterSub";
import { FieldFilterSub } from "./FieldFilterSub";
import type { FieldChoice, TicketFieldCondition } from "./field-views";
import {
  builtInBoardColumns,
  columnById,
  statusFilterOptions,
  type BoardColumnSpec,
} from "./board-columns";
import { statusCountKey } from "@/lib/statuses";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { LazyTicketPicker } from "./LazyPickers";
import type { Dimension, FiltersMenuState } from "./filters-menu";
import type { TicketFiltersProps } from "./TicketFilters";

const groupDimension = (id: string): Dimension => `tag-group:${id}`;

function statusFilterLabel(column: BoardColumnSpec) {
  return column.unmapped ? `${column.name} (all statuses)` : column.name;
}

export function TicketFiltersMenuContent(
  applied: TicketFiltersProps & { menu: FiltersMenuState },
) {
  const { menu } = applied;
  const parentMenu = useRef<HTMLDivElement>(null);
  const current = {
    status: applied.status,
    availability: applied.availability,
    plan: applied.plan,
    tags: applied.tags,
    tagGroups: applied.tagGroups,
    typeFilter: applied.typeFilter,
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
    if (draft.typeFilter !== applied.typeFilter)
      applied.setTypeFilter?.(draft.typeFilter);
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
  const previousOpen = useRef(menu.open);
  useEffect(() => {
    if (previousOpen.current && !menu.open) commit();
    previousOpen.current = menu.open;
  }, [menu.open]);
  function stage<K extends keyof typeof draft>(
    key: K,
    value: (typeof draft)[K],
  ) {
    setDraft((prev) => ({ ...prev, [key]: value }));
  }
  // Drafts apply only after the picker closes; rows stay in place while choosing.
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
    setTypeFilter: (value: TicketTypeFilter | undefined) =>
      stage("typeFilter", value),
    setFamily: (value: string) => stage("family", value),
    setFieldChoices: (value: FieldChoice[]) => stage("fieldChoices", value),
    resetPaging: () => {},
  };
  const agents = p.agents ?? [];
  const tagList = p.tags
    .split(",")
    .map((tag) => tag.trim())
    .filter(Boolean);
  const update = (setter: (value: string) => void, value: string) => {
    setter(value);
    p.resetPaging();
  };
  const shown = {
    Status: p.navigation.kind !== "progress",
    Availability: p.navigation.kind !== "ready",
    Plan: !p.navigation.plan,
  };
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
        .filter((tag) => tag.group_id === null && !tag.converted_to_type)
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
  const labelForStatus = (column: BoardColumnSpec) => {
    const name = column.name.toLowerCase();
    if (
      column.id === column.kind &&
      source.filterStatuses?.some((step) => step.name.toLowerCase() === name)
    )
      return `${column.name} (all statuses)`;
    if (
      !column.waiting &&
      source.columns.some(
        (step) => step.waiting && step.name.toLowerCase() === name,
      )
    )
      return `${column.name} (workflow step)`;
    return statusFilterLabel(column);
  };
  const statusCount = (column: BoardColumnSpec) =>
    (p.status && !p.statusMissing) || !p.counts
      ? undefined
      : column.unmapped
        ? p.counts[statusCountKey[column.kind]]
        : column.matchingIds
          ? p.counts.project_statuses &&
            column.matchingIds.reduce(
              (total, id) => total + (p.counts?.project_statuses?.[id] ?? 0),
              0,
            )
          : column.id === column.kind ||
              source.columns.some(({ id }) => id === column.id)
            ? source.total(p.counts, column)
            : p.counts.project_statuses?.[column.id];
  const chosen =
    p.status && !p.statusMissing ? columnById(source, p.status) : undefined;
  // Optional kinds stay hidden when their filters have no matches.
  const statusOptions = statusFilterOptions(source).filter(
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
              chosen ? labelForStatus(chosen) : p.statusMissing?.reason,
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
                  <StatusIcon
                    status={column.kind}
                    color={column.color}
                    decorative
                  />
                  {labelForStatus(column)}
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
      {Boolean(p.types?.length || p.typeFilter) && (
        <TypeFilterSub
          types={p.types}
          filter={p.typeFilter}
          onChange={p.setTypeFilter}
          sub={sub("Type")}
          meta={valueMeta(
            p.typeFilter
              ? String(
                  p.typeFilter.ids.length + Number(p.typeFilter.include_empty),
                )
              : undefined,
          )}
          onFocusOutside={keepSubmenuOnParentFocus}
        />
      )}
      {p.tagVocabulary?.groups.map((group) => {
        const label =
          group.name === "Type" && (p.types?.length || p.typeFilter)
            ? "Type tags"
            : group.name;
        const selected = p.tagGroups.find(
          ({ group_id }) => group_id === group.id,
        );
        const tags =
          p.tagVocabulary?.tags.filter(
            (tag) =>
              tag.group_id === group.id &&
              (!tag.converted_to_type || selected?.tag_ids.includes(tag.id)),
          ) ?? [];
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
              <span className="truncate">{label}</span>
              {valueMeta(count ? String(count) : undefined)}
            </DropdownMenuSubTrigger>
            <DropdownMenuSubContent
              aria-label={label}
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
                <span className="truncate">No {group.name.toLowerCase()}</span>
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
          agents={agents}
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
        <DropdownMenuSubTrigger
          onPointerEnter={() => {
            void LazyTicketPicker.preload({ speculative: true }).catch(
              () => {},
            );
          }}
          onFocus={() => {
            void LazyTicketPicker.preload({ speculative: true }).catch(
              () => {},
            );
          }}
        >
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
            <LazyTicketPicker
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
  );
}

function MenuCount({ value }: { value: number | undefined }) {
  if (value === undefined) return null;
  return <span className="filters-menu-count">{value}</span>;
}
