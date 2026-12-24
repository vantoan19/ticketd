import { useRef, useState } from "react";
import { Plus } from "@/features/settings/icons";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { ChoiceList } from "@/components/ui/choice-list";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure, sentence } from "@/lib/api/describe-failure";
import {
  ticketTagGroupsClient,
  type TicketTag,
  type TicketTagGroup,
  type TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import { plural } from "@/lib/format";
import { useWrote } from "@/lib/workspace-reads";

export function AddTagPopover({
  group,
  vocabulary,
  disabled,
  busy,
  onMove,
}: {
  group: TicketTagGroup;
  vocabulary: TicketTagVocabulary;
  disabled: boolean;
  busy: boolean;
  onMove: (tag: TicketTag, trigger: HTMLButtonElement | null) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [creating, setCreating] = useState(false);
  const [failure, setFailure] = useState<{
    name: string;
    requestId: string;
    description: ReturnType<typeof describeFailure>;
  } | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const status = useStatusLine();
  const wrote = useWrote();
  const unavailable = disabled || busy || creating;
  const eligible = vocabulary.tags.filter((tag) => tag.group_id !== group.id);
  const search = query.trim().toLowerCase();
  const alreadyInGroup = vocabulary.tags.some(
    (tag) => tag.group_id === group.id && tag.name === search,
  );

  async function create(name: string) {
    if (unavailable) return;
    const requestId =
      failure?.name === name ? failure.requestId : crypto.randomUUID();
    setCreating(true);
    try {
      const tag = await ticketTagGroupsClient.addTag(group.id, name, requestId);
      setOpen(false);
      setQuery("");
      setFailure(null);
      void wrote();
      status.show({ message: `Added ${tag.name} to ${group.name}` });
    } catch (reason) {
      setFailure({
        name,
        requestId,
        description: describeFailure(reason, "add the tag", { readable: true }),
      });
    } finally {
      setCreating(false);
    }
  }

  return (
    <Popover
      open={open}
      onOpenChange={(value) => {
        if (creating || (value && unavailable)) return;
        setOpen(value);
        if (!value && !failure) setQuery("");
      }}
    >
      <PopoverTrigger asChild>
        <Button
          ref={trigger}
          variant="ghost"
          size="sm"
          disabled={disabled}
          aria-disabled={busy || creating || undefined}
        >
          <Plus aria-hidden data-icon="inline-start" />
          Add tag
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        variant="list"
        aria-label="Tags to add"
        onInteractOutside={(event) => {
          if (creating) event.preventDefault();
        }}
      >
        <ChoiceList
          label={`Add a tag to ${group.name}`}
          searchPlaceholder="Search or create a tag"
          query={query}
          onQueryChange={(value) => {
            if (creating) return;
            setQuery(value);
            if (value.trim() !== failure?.name) setFailure(null);
          }}
          groups={eligible
            .filter((tag) => tag.name.includes(search))
            .map((tag) => {
              const source = vocabulary.groups.find(
                ({ id }) => id === tag.group_id,
              );
              return {
                value: tag.id,
                label: tag.name,
                disabled: unavailable,
                meta: source
                  ? `In ${source.name}`
                  : plural(tag.usage_count, "ticket"),
              };
            })}
          onSelect={(id) => {
            const tag = eligible.find((tag) => tag.id === id);
            if (unavailable || !tag) return;
            setOpen(false);
            setQuery("");
            setFailure(null);
            onMove(tag, trigger.current);
          }}
          create={(name) => void create(name)}
          canCreate={() => !unavailable && !alreadyInGroup && !failure}
          empty={
            creating || failure
              ? null
              : alreadyInGroup
                ? `Already in ${group.name}`
                : "No other tags"
          }
          notice={creating && !failure && <span role="status">Creating…</span>}
        />
        {failure && (
          <Alert tone="error" flat>
            <AlertTitle>{failure.description.title}</AlertTitle>
            <AlertDescription>
              {failure.description.code === "conflict"
                ? sentence(failure.description.details)
                : failure.description.sentence}
            </AlertDescription>
            {failure.description.action === "retry" && (
              <AlertActions>
                <Button
                  type="button"
                  variant="secondary"
                  size="compact"
                  busy={creating}
                  disabled={disabled || busy}
                  onClick={() => void create(failure.name)}
                >
                  Retry
                </Button>
              </AlertActions>
            )}
          </Alert>
        )}
      </PopoverContent>
    </Popover>
  );
}
