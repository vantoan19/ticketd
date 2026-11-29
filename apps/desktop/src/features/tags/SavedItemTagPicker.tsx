import { useMemo, useRef, useState, type ReactElement } from "react";
import { ChoiceList } from "@/components/ui/choice-list";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { toFailure } from "@/lib/api/bridge-failure";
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
import {
  useSavedItemTagGroupChange,
  type ChangeSavedItemTagGroup,
} from "./saved-item-tag-group-change";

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
  onGroupChange: ChangeSavedItemTagGroup;
  children: ReactElement;
  side?: "top" | "right" | "bottom" | "left";
  anchor?: ReactElement;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const changeGroup = useSavedItemTagGroupChange(onGroupChange);
  const [ownOpen, setOwnOpen] = useState(false);
  const open = controlledOpen ?? ownOpen;
  const read = useRead(ticketTagVocabularyRead, open ? null : skip);
  const vocabulary = useMemo(
    () => tagVocabularyForCollection(read.value, collection),
    [collection, read.value],
  );
  const [error, setError] = useState<{
    failure: FailureDescription;
    retry?: TicketTagChoice;
  } | null>(null);
  const retryChoice = error?.retry;
  const [saving, setSaving] = useState(false);
  const writeInFlight = useRef(false);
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
    if (
      writeInFlight.current ||
      !vocabulary ||
      read.failure ||
      vocabulary.read_only
    )
      return;
    writeInFlight.current = true;
    setSaving(true);
    setError(null);
    try {
      if (choice.kind === "group") await changeGroup(choice);
      else await onToggle(choice.name, !choice.removing);
    } catch (reason) {
      const action =
        choice.kind === "group"
          ? `change ${choice.group.name}`
          : `${choice.removing ? "remove" : "add"} the tag ${choice.name}`;
      const failure = describeFailure(reason, action);
      if (choice.kind === "group" || toFailure(reason).kind === "conflict") {
        if (choice.kind === "ordinary") await read.retry();
        setError({
          failure: {
            ...failure,
            sentence: `${failure.sentence} Review the checked value and choose again.`,
          },
        });
        focusSearch();
      } else {
        setError({ failure, retry: choice });
      }
    } finally {
      writeInFlight.current = false;
      setSaving(false);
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
              synthetic: change.kind === "group" && change.next === null,
              ...(change.kind === "group"
                ? { ...(group && { group }), ...(groupId && { groupId }) }
                : { group: "Other tags", groupId: "ordinary-tags" }),
              disabled: saving || (vocabulary?.read_only ?? true),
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
          {...(!saving &&
            vocabulary &&
            !read.failure &&
            !vocabulary.read_only && { create })}
          empty={
            vocabulary && !read.failure && !saving ? "No matching tags" : null
          }
          notice={
            saving ? (
              <span role="status">Saving tags…</span>
            ) : !vocabulary && !read.failure ? (
              "Loading tags…"
            ) : undefined
          }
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
            {...(retryChoice && {
              onRetry: () => {
                focusSearch();
                void select(retryChoice);
              },
            })}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}
