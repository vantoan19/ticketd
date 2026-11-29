import { useRef, useState } from "react";
import { Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ChoiceList } from "@/components/ui/choice-list";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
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
  const [creating, setCreating] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const status = useStatusLine();
  const wrote = useWrote();
  const unavailable = disabled || busy || creating;
  const eligible = vocabulary.tags.filter((tag) => tag.group_id !== group.id);

  async function create(name: string) {
    if (unavailable) return;
    setOpen(false);
    setCreating(true);
    try {
      const tag = await ticketTagGroupsClient.addTag(group.id, name);
      void wrote();
      status.show({ message: `Added ${tag.name} to ${group.name}` });
    } catch (reason) {
      const failure = describeFailure(reason, "add the tag", {
        readable: true,
      });
      status.show({
        message: `${failure.title}. ${failure.sentence}`,
        tone: "error",
        details: failure.details,
        ...(failure.action === "retry" && {
          action: { label: "Retry", run: () => create(name) },
        }),
      });
    } finally {
      setCreating(false);
    }
  }

  return (
    <Popover
      open={open}
      onOpenChange={(value) => {
        if (!value || !unavailable) setOpen(value);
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
      <PopoverContent align="end" variant="list" aria-label="Tags to add">
        <ChoiceList
          label={`Add a tag to ${group.name}`}
          searchPlaceholder="Search or create a tag"
          groups={eligible.map((tag) => {
            const source = vocabulary.groups.find(
              ({ id }) => id === tag.group_id,
            );
            return {
              value: tag.id,
              label: tag.name,
              meta: source
                ? `In ${source.name}`
                : plural(tag.usage_count, "ticket"),
            };
          })}
          onSelect={(id) => {
            const tag = eligible.find((tag) => tag.id === id);
            if (unavailable || !tag) return;
            setOpen(false);
            onMove(tag, trigger.current);
          }}
          create={(name) => void create(name)}
          empty="No other tags"
        />
      </PopoverContent>
    </Popover>
  );
}
