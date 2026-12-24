import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useRef, useState } from "react";
import {
  ArrowLeft,
  ChevronRight,
  File,
  Layers,
  Tag,
  Tags,
  X,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { ChoiceList, type Choice } from "@/components/ui/choice-list";
import { FilterChip } from "@/components/ui/badge";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
} from "@/components/ui/dropdown-menu";
import {
  Popover,
  PopoverContent,
  PopoverFooter,
  PopoverTrigger,
} from "@/components/ui/popover";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import type {
  LibraryTagFilter,
  LibraryTagGroupFilter,
} from "@/lib/api/library-tag-filter";
import type {
  TagCollection,
  TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import { useLibraryTagDisplay } from "./library-tags";

export function LibraryTagDisplayOptions({
  grouped,
  onChange,
  defaultLabel,
}: {
  grouped: boolean;
  onChange: (grouped: boolean) => void;
  defaultLabel: string;
}) {
  return (
    <>
      <DropdownMenuLabel>Arrange library</DropdownMenuLabel>
      <DropdownMenuRadioGroup
        value={grouped ? "tag" : "default"}
        onValueChange={(value) => onChange(value === "tag")}
      >
        <DropdownMenuRadioItem value="default">
          <Layers aria-hidden="true" />
          {defaultLabel}
        </DropdownMenuRadioItem>
        <DropdownMenuRadioItem value="tag">
          <Tags aria-hidden="true" />
          Group by tag
        </DropdownMenuRadioItem>
      </DropdownMenuRadioGroup>
    </>
  );
}

function libraryTagFilterActive(filter: LibraryTagFilter | undefined) {
  return Boolean(
    filter?.tags?.length ||
    filter?.tag_ids?.length ||
    filter?.tag_groups?.length ||
    filter?.untagged,
  );
}

function toggled(values: string[] | undefined, value: string) {
  return values?.includes(value)
    ? values.filter((entry) => entry !== value)
    : [...(values ?? []), value];
}

const emptyLabel = (name: string) => `No ${name.toLowerCase()}`;
const tagIcon = (tag: TicketTagVocabulary["tags"][number]) => (
  <TagChoiceIcon color={tag.color} icon={tag.icon} size="picker" />
);

type FileTypes = {
  options: Choice[];
  selected: string;
  onSelect: (id: string) => void;
  onClear: () => void;
};

export function LibraryTagFilterMenu({
  collection,
  filter,
  onChange,
  fileTypes,
}: {
  collection: TagCollection;
  filter: LibraryTagFilter | undefined;
  onChange: (filter: LibraryTagFilter | undefined) => void;
  fileTypes?: FileTypes;
}) {
  const [open, setOpen] = useState(false);
  const read = useLibraryTagDisplay(collection, open);
  const { vocabulary } = read;
  const loadingTags = !vocabulary && !read.failure;
  const [dimension, setDimension] = useState<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const groups = vocabulary?.groups ?? [];
  const tags = vocabulary?.tags ?? [];
  const group = groups.find(({ id }) => id === dimension);
  const selectedGroup = filter?.tag_groups?.find(
    ({ group_id }) => group_id === dimension,
  );
  const empty = "empty";
  const ordinary = dimension === "ordinary";
  const types = dimension === "types";
  const dimensionTags = tags.filter(
    (tag) => tag.group_id === (group?.id ?? null),
  );
  const namedChoices = dimensionTags.filter(({ name }) =>
    filter?.tags?.includes(name),
  );
  const selectedTagIds = [
    ...new Set([
      ...(group ? (selectedGroup?.tag_ids ?? []) : (filter?.tag_ids ?? [])),
      ...namedChoices.map(({ id }) => id),
    ]),
  ];
  const selectedChoices = selectedGroup?.include_empty
    ? [...selectedTagIds, empty]
    : selectedTagIds;
  const remainingNames = filter?.tags?.filter(
    (name) => !namedChoices.some((choice) => choice.name === name),
  );

  function change(next: LibraryTagFilter) {
    onChange(libraryTagFilterActive(next) ? next : undefined);
  }

  function choose(value: string) {
    if (types) fileTypes?.onSelect(value);
    else if (ordinary)
      change({
        ...filter,
        ...(remainingNames && { tags: remainingNames }),
        tag_ids: toggled(selectedTagIds, value),
      });
    else if (group) {
      const next: LibraryTagGroupFilter = {
        group_id: group.id,
        tag_ids:
          value === empty ? selectedTagIds : toggled(selectedTagIds, value),
        include_empty:
          value === empty
            ? !selectedGroup?.include_empty
            : (selectedGroup?.include_empty ?? false),
      };
      change({
        ...filter,
        ...(remainingNames && { tags: remainingNames }),
        tag_groups: [
          ...(filter?.tag_groups?.filter(
            ({ group_id }) => group_id !== group.id,
          ) ?? []),
          ...(next.tag_ids.length || next.include_empty ? [next] : []),
        ],
      });
    } else if (value === "untagged")
      change({ ...filter, untagged: !filter?.untagged });
    else {
      setDimension(value);
      requestAnimationFrame(() =>
        root.current
          ?.querySelector<HTMLElement>("[cmdk-input], [cmdk-root]")
          ?.focus(),
      );
    }
  }

  const nextArrow = <ChevronRight className="size-3.5" aria-hidden="true" />;
  const clearOption: Choice | undefined = group
    ? {
        value: empty,
        label: emptyLabel(group.name),
        icon: <X aria-hidden="true" />,
      }
    : undefined;
  const options: Choice[] =
    group || ordinary
      ? dimensionTags.map((tag) => ({
          value: tag.id,
          label: tag.name,
          icon: tagIcon(tag),
        }))
      : types
        ? (fileTypes?.options ?? [])
        : [
            ...(fileTypes
              ? [
                  {
                    value: "types",
                    label: "File type",
                    icon: <File aria-hidden="true" />,
                    meta: nextArrow,
                  },
                ]
              : []),
            ...groups.map((entry) => ({
              value: entry.id,
              label: entry.name,
              icon: <Layers aria-hidden="true" />,
              meta: nextArrow,
            })),
            {
              value: "ordinary",
              label: "Other tags",
              icon: <Tags aria-hidden="true" />,
              meta: nextArrow,
            },
            {
              value: "untagged",
              label: "Untagged",
              icon: <Tag aria-hidden="true" />,
            },
          ];
  const dimensionLabel = group?.name ?? (ordinary ? "Other tags" : "File type");
  const selected = types
    ? (fileTypes?.selected ?? "")
    : dimension
      ? selectedChoices
      : filter?.untagged
        ? ["untagged"]
        : [];
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) {
          setDimension(null);
        }
      }}
    >
      <PopoverTrigger asChild>
        <IconButton
          label="Filters"
          size="icon-compact"
          data-filtered={libraryTagFilterActive(filter) || undefined}
        >
          <DesktopIcon name="ListFilter" />
        </IconButton>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        variant="form-footer"
        aria-label="Filters"
        data-library-overlay
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          root.current?.querySelector<HTMLElement>("[cmdk-root]")?.focus();
        }}
      >
        <div ref={root} className="p-1">
          {dimension ? (
            <Button
              variant="ghost"
              size="sm"
              className="mb-1 justify-start"
              aria-label="All filters"
              onClick={() => {
                setDimension(null);
                requestAnimationFrame(() => {
                  root.current
                    ?.querySelector<HTMLElement>("[cmdk-root]")
                    ?.focus();
                });
              }}
            >
              <ArrowLeft aria-hidden="true" /> {dimensionLabel}
            </Button>
          ) : (
            <div className="px-2 py-1 text-xs text-muted-foreground">
              Filter by
            </div>
          )}
          <ChoiceList
            key={dimension ?? "all"}
            label={dimension ? `${dimensionLabel} choices` : "Filter by"}
            groups={options}
            {...(clearOption && { clear: clearOption })}
            selected={selected}
            onSelect={choose}
            autoFocus={!dimension}
            empty={types ? "No file types" : vocabulary ? "No tags" : null}
            {...(ordinary && { searchPlaceholder: "Search tags…" })}
            notice={
              loadingTags && !types ? (
                <span role="status">Loading tags…</span>
              ) : undefined
            }
          />
          {read.failure && !types && (
            <FailureState
              size="inline"
              className="mx-2 my-1"
              failure={{ ...read.failure, action: "retry" }}
              onRetry={() => void read.retry()}
              detailsVariant="popover"
              {...(vocabulary && {
                label: "Can’t refresh. Showing the last list.",
              })}
            />
          )}
        </div>
        <PopoverFooter
          leading={
            <Button
              type="button"
              size="compact"
              variant="ghost"
              disabled={
                !libraryTagFilterActive(filter) &&
                (!fileTypes || fileTypes.selected === "all")
              }
              onClick={() => {
                fileTypes?.onClear();
                onChange(undefined);
              }}
            >
              Clear all
            </Button>
          }
          trailing={
            <Button type="button" size="compact" onClick={() => setOpen(false)}>
              Done
            </Button>
          }
        />
      </PopoverContent>
    </Popover>
  );
}

export function LibraryTagFilterChips({
  filter,
  vocabulary,
  onChange,
}: {
  filter: LibraryTagFilter;
  vocabulary: TicketTagVocabulary | undefined;
  onChange: (filter: LibraryTagFilter | undefined) => void;
}) {
  const groups = new Map(
    vocabulary?.groups.map((entry) => [entry.id, entry.name]),
  );
  const tags = new Map(vocabulary?.tags.map((entry) => [entry.id, entry.name]));
  function change(next: LibraryTagFilter) {
    onChange(libraryTagFilterActive(next) ? next : undefined);
  }
  return (
    <>
      {filter.tag_groups?.map(({ group_id, tag_ids, include_empty }) => {
        const label = groups.get(group_id) ?? "Tag group";
        const values = tag_ids.map((id) => tags.get(id) ?? "Unavailable tag");
        if (include_empty) values.push(emptyLabel(label));
        return (
          <FilterChip
            key={group_id}
            dimension={label}
            value={
              values.length > 3
                ? `${values[0]}, ${values[1]} or ${values.length - 2} more`
                : values.join(" or ")
            }
            valueTitle={values.length > 3 ? values.join(" or ") : undefined}
            removeLabel={`Remove ${label} filter`}
            onRemove={() =>
              change({
                ...filter,
                tag_groups:
                  filter.tag_groups?.filter(
                    (entry) => entry.group_id !== group_id,
                  ) ?? [],
              })
            }
          />
        );
      })}
      {filter.tag_ids?.map((id) => (
        <FilterChip
          key={id}
          dimension="Tag"
          value={tags.get(id) ?? "Unavailable tag"}
          removeLabel={`Remove tag filter ${tags.get(id) ?? "Unavailable tag"}`}
          onRemove={() =>
            change({
              ...filter,
              tag_ids: filter.tag_ids?.filter((tag) => tag !== id) ?? [],
            })
          }
        />
      ))}
      {filter.tags?.map((name) => (
        <FilterChip
          key={name}
          dimension="Tag"
          value={name}
          removeLabel={`Remove tag filter ${name}`}
          onRemove={() =>
            change({
              ...filter,
              tags: filter.tags?.filter((tag) => tag !== name) ?? [],
            })
          }
        />
      ))}
      {filter.untagged && (
        <FilterChip
          dimension=""
          value="Untagged"
          removeLabel="Remove Untagged filter"
          onRemove={() => change({ ...filter, untagged: false })}
        />
      )}
    </>
  );
}
