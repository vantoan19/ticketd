import { useState } from "react";
import { Clock } from "@/lib/icons";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { formatTime } from "@/lib/format";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import {
  snoozeChoices,
  snoozeInstant,
  type Entry,
  type SnoozeChoice,
} from "./inboxModel";

function SnoozeButton({
  label,
  disabledReason,
  ...props
}: React.ComponentProps<typeof Button> & {
  label: string;
  disabledReason?: string | null | undefined;
}) {
  return (
    <Tooltip
      content={
        disabledReason ??
        (label === "Snooze"
          ? "Snooze this reminder"
          : "Remind me on this Ticket")
      }
      shortcut={shortcutLabel("inbox-remind")}
    >
      <Button
        variant="ghost"
        size="compact"
        aria-keyshortcuts={ariaKeyShortcuts("inbox-remind")}
        {...props}
      >
        <DesktopIcon name="Clock" size={14} />
        {label}
        <ButtonKeyHint>{shortcutLabel("inbox-remind")}</ButtonKeyHint>
      </Button>
    </Tooltip>
  );
}

/** Snooze is a menu whose rows say when the reminder comes back (list I-03). */
export function Snooze({
  entry,
  snooze,
  openRequest,
  label,
  disabled = false,
  disabledReason,
}: {
  entry: Pick<Entry, "reference">;
  label?: string;
  disabled?: boolean;
  disabledReason?: string | null | undefined;
  snooze: (choice: SnoozeChoice) => Promise<void>;
  /** Bumped by H on the row, to open the menu from the keyboard. */
  openRequest: number;
}) {
  const [open, setOpen] = useState(false);
  const [seen, setSeen] = useState(openRequest);
  if (seen !== openRequest) {
    setSeen(openRequest);
    setOpen(true);
  }
  const now = new Date();
  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger asChild>
        {label ? (
          <SnoozeButton
            label={label}
            disabled={disabled}
            disabledReason={disabledReason}
          />
        ) : (
          <IconButton
            disabled={disabled}
            label={`Snooze reminder for ${entry.reference}`}
            tooltipSide="top"
            aria-keyshortcuts="H"
          >
            <Clock />
          </IconButton>
        )}
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" aria-label="Snooze until">
        <DropdownMenuLabel>Snooze until</DropdownMenuLabel>
        <DropdownMenuSeparator />
        {snoozeChoices.map((choice) => (
          <DropdownMenuItem
            key={choice.value}
            disabled={disabled}
            onSelect={() => void snooze(choice.value)}
          >
            <Clock aria-hidden="true" />
            {choice.label}
            <span className="inbox-snooze-time">
              {formatTime(new Date(snoozeInstant(choice.value, now)))}
            </span>
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
