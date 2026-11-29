import { useMemo, useRef, useState, type ReactElement } from "react";
import { ChoiceList } from "@/components/ui/choice-list";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  tagVocabularyForCollection,
  type TagCollection,
} from "@/lib/api/ticket-tag-groups";
import { skip, ticketTagVocabularyRead, useRead } from "@/lib/workspace-reads";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import {
  ordinaryTagChoice,
  ticketTagChoices,
  type TicketTagChoice,
} from "@/features/tickets/ticket-tag-choices";

export function SavedItemTagPicker({
  collection,
  names,
  onToggle,
  onGroupChange,
  children,
  side = "bottom",
  anchor,
  open: controlledOpen,
  onOpenChange,
}: {
  collection: Exclude<TagCollection, "tickets">;
  names: readonly string[];
  onToggle: (name: string, present: boolean) => Promise<void>;
  onGroupChange: (
    groupId: string,
    expectedTagId: string | null,
    tagId: string | null,
  ) => Promise<void>;
  children: ReactElement;
  side?: "top" | "right" | "bottom" | "left";
  anchor?: ReactElement;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const [ownOpen, setOwnOpen] = useState(false);
  const open = controlledOpen ?? ownOpen;
  const read = useRead(ticketTagVocabularyRead, open ? null : skip);
  const vocabulary = useMemo(
    () => tagVocabularyForCollection(read.value, collection),
    [collection, read.value],
  );
  const [error, setError] = useState<{
    failure: FailureDescription;
    choice: TicketTagChoice;
  } | null>(null);
  const saving = useRef(false);
  const popover = useRef<HTMLDivElement>(null);
  const focusSearch = () =>
    popover.current
      ?.querySelector<HTMLInputElement>('[role="combobox"]')
      ?.focus();
  const choices =
    vocabulary && !read.failure
      ? ticketTagChoices(
          names,
          vocabulary.tags.map((tag) => tag.name),
          vocabulary,
        )
      : [];
  const select = async (choice: TicketTagChoice) => {
    if (saving.current || !vocabulary || read.failure || vocabulary.read_only)
      return;
    saving.current = true;
    setError(null);
    try {
      if (choice.kind === "group") {
        await onGroupChange(
          choice.group.id,
          choice.previous?.id ?? null,
          choice.next?.id ?? null,
        );
      } else {
        await onToggle(choice.name, !choice.removing);
      }
    } catch (reason) {
      const action =
        choice.kind === "group"
          ? `change ${choice.group.name}`
          : `${choice.removing ? "remove" : "add"} the tag ${choice.name}`;
      setError({ failure: describeFailure(reason, action), choice });
    } finally {
      saving.current = false;
    }
  };
  const create = (query: string) =>
    void select(ordinaryTagChoice(query, names, true).change);
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        if (controlledOpen === undefined) setOwnOpen(next);
        onOpenChange?.(next);
        if (!next) setError(null);
      }}
    >
      {anchor && <PopoverAnchor asChild>{anchor}</PopoverAnchor>}
      <PopoverTrigger asChild>{children}</PopoverTrigger>
      <PopoverContent
        ref={popover}
        variant="list"
        align="start"
        side={side}
        aria-label="Edit tags"
      >
        <ChoiceList
          label="Tag choices"
          searchPlaceholder="Search tags…"
          groups={choices.map(
            ({ change, color, artwork, value, label, group, groupId }) => ({
              value,
              label,
              ...(change.kind === "group"
                ? { ...(group && { group }), ...(groupId && { groupId }) }
                : { group: "Other tags", groupId: "ordinary-tags" }),
              disabled: vocabulary?.read_only ?? true,
              icon: (
                <TagChoiceIcon
                  color={color}
                  icon={artwork}
                  empty={change.kind === "group" && change.next === null}
                  size="picker"
                />
              ),
            }),
          )}
          selected={choices
            .filter((choice) => choice.selected)
            .map((choice) => choice.value)}
          onSelect={(value) => {
            const choice = choices.find((option) => option.value === value);
            if (choice) void select(choice.change);
          }}
          {...(vocabulary &&
            !read.failure &&
            !vocabulary.read_only && { create })}
          empty={vocabulary && !read.failure ? "No matching tags" : null}
          notice={!vocabulary && !read.failure ? "Loading tags…" : undefined}
        />
        {read.failure && (
          <FailureAlert
            size="compact"
            failure={read.failure}
            onRetry={() => {
              focusSearch();
              void read.retry();
            }}
          />
        )}
        {error && (
          <FailureAlert
            size="compact"
            failure={error.failure}
            onRetry={() => {
              focusSearch();
              void select(error.choice);
            }}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}
