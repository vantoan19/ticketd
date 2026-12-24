import { Ellipsis, Palette } from "@/features/settings/icons";
import { useState } from "react";
import { cn } from "cn";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { useStatusLine } from "@/components/ui/use-status-line";
import { failureText } from "@/lib/api/describe-failure";
import {
  ticketTagGroupsClient,
  ticketTagLooks,
  type TicketTag,
  type TicketTagLook,
} from "@/lib/api/ticket-tag-groups";
import { TicketTagPill } from "@/features/tickets/TicketTagPill";
import { useWrote } from "@/lib/workspace-reads";

type Props = {
  groupId: string | null;
  label: string;
  look: TicketTagLook;
  example: TicketTag | undefined;
  disabled: boolean;
};

export function TagLookMenu(props: Props) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          variant="ghost"
          size="icon-row-action"
          label={`${props.label} actions`}
          disabled={props.disabled}
        >
          <Ellipsis aria-hidden />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuLabel>Look</DropdownMenuLabel>
        <TagLookRadioGroup {...props} />
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function TagLookMenuItems(props: Props) {
  const [saving, setSaving] = useState(false);
  return (
    <DropdownMenuSub>
      <DropdownMenuSubTrigger disabled={props.disabled || saving}>
        <Palette aria-hidden="true" />
        Look
      </DropdownMenuSubTrigger>
      <DropdownMenuSubContent>
        <TagLookRadioGroup {...props} onSavingChange={setSaving} />
      </DropdownMenuSubContent>
    </DropdownMenuSub>
  );
}

function TagLookRadioGroup({
  groupId,
  look,
  example,
  disabled,
  onSavingChange,
}: Props & { onSavingChange?: (saving: boolean) => void }) {
  const [saving, setSaving] = useState(false);
  const wrote = useWrote();
  const statusLine = useStatusLine();
  const sampleColor = example?.color ?? "neutral";
  async function setLook(value: string) {
    const next = ticketTagLooks.find((option) => option === value);
    if (!next || next === look || saving || disabled) return;
    setSaving(true);
    onSavingChange?.(true);
    try {
      await ticketTagGroupsClient.updateLook(groupId, next);
      await wrote();
    } catch (reason) {
      statusLine.show({
        message: failureText(reason, "save the tag look"),
        tone: "error",
        action: { label: "Retry", run: () => setLook(value) },
      });
    } finally {
      setSaving(false);
      onSavingChange?.(false);
    }
  }
  return (
    <DropdownMenuRadioGroup
      value={look}
      onValueChange={(value) => void setLook(value)}
    >
      {ticketTagLooks.map((appearance) => (
        <DropdownMenuRadioItem
          key={appearance}
          value={appearance}
          disabled={disabled || saving}
        >
          <span className="flex min-w-0 flex-1 items-center gap-3">
            <span className="min-w-14 flex-1">
              {appearance.charAt(0).toUpperCase() + appearance.slice(1)}
            </span>
            <span
              aria-hidden
              className={cn(
                "flex min-w-0 [&_[data-artwork]:has(>svg)]:size-3!",
                appearance !== "dot" && "[&_[data-artwork]]:text-inherit!",
              )}
            >
              <TicketTagPill
                tag={{
                  name: example?.name ?? "tag",
                  color: sampleColor === "neutral" ? "red" : sampleColor,
                  description: null,
                  icon: example?.icon ?? null,
                  group: null,
                  look: appearance,
                  primary: false,
                }}
                disclosure="none"
              />
            </span>
          </span>
        </DropdownMenuRadioItem>
      ))}
    </DropdownMenuRadioGroup>
  );
}
