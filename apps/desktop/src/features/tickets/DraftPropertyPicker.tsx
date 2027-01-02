import { useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import type { Choice } from "@/components/ui/choice-list";
import { TicketPropertyChoices } from "./TicketCommandPicker";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { StatusIcon } from "./StatusIcon";
import { useWaitingDelay } from "@/lib/waiting";
import { useTicketSearch } from "./useTicketSearch";
import {
  shortcutLabel,
  matchesShortcut,
  type ShortcutId,
} from "@/lib/shortcuts";

/** An unpublished property: selecting a choice only changes the local draft. */
export function DraftPropertyPicker({
  label,
  display,
  buttonText,
  icon,
  selected,
  options,
  disabled,
  onSelect,
  onCreate,
  shortcut,
  query,
  onQueryChange,
  notice,
  empty,
}: {
  notice?: ReactNode;
  empty?: string;
  query?: string;
  onQueryChange?: (query: string) => void;
  label: string;
  display: string;
  buttonText?: string;
  icon: ReactNode;
  selected: string | readonly string[];
  options: Choice[];
  disabled: boolean;
  onSelect: (value: string) => void;
  onCreate?: (value: string) => void;
  shortcut?: ShortcutId;
}) {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!shortcut || disabled) return;
    const handler = (event: KeyboardEvent) => {
      if (
        !matchesShortcut(event, shortcut) ||
        event.isComposing ||
        event.repeat
      )
        return;
      const target = event.target;
      if (
        target instanceof Element &&
        target.closest("input, textarea, [contenteditable], [cmdk-root]")
      )
        return;
      event.preventDefault();
      setOpen(true);
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [shortcut, disabled]);

  return (
    <Popover open={open && !disabled} onOpenChange={setOpen}>
      <Tooltip
        content={label}
        {...(shortcut && { shortcut: shortcutLabel(shortcut) })}
      >
        <PopoverTrigger asChild>
          <Button
            type="button"
            variant="property"
            size="compact"
            disabled={disabled}
            aria-label={`${label}: ${display || "none"}`}
          >
            {icon}
            <span className="min-w-0 truncate">
              {buttonText ?? (display || label)}
            </span>
          </Button>
        </PopoverTrigger>
      </Tooltip>
      <PopoverContent
        align="start"
        side="bottom"
        variant="constrained-list"
        data-pin-search={label === "Tags" || undefined}
        data-choices=""
        aria-label={`${label} choices`}
      >
        <TicketPropertyChoices
          scope={label}
          {...(notice !== undefined && { notice })}
          {...(empty !== undefined && { empty })}
          {...(query !== undefined && { query })}
          {...(onQueryChange && { onQueryChange })}
          selected={selected}
          options={options}
          disabled={disabled}
          onSelect={(value) => {
            onSelect(value);
            if (typeof selected === "string") setOpen(false);
          }}
          {...(onCreate && { onCreate })}
        />
      </PopoverContent>
    </Popover>
  );
}

export function DraftBlockerPicker({
  values,
  disabled,
  onChange,
}: {
  values: string[];
  disabled: boolean;
  onChange: (values: string[]) => void;
}) {
  const [query, setQuery] = useState("");
  const { results, pending, failure, retry } = useTicketSearch(
    query,
    true,
    (ticket) => !ticket.trashed,
    { includeEmpty: true, limit: Infinity },
  );
  const waiting = useWaitingDelay(pending, query.trim());
  return (
    <DraftPropertyPicker
      label="Blocked by"
      query={query}
      onQueryChange={setQuery}
      empty={pending || failure ? "" : "No matches"}
      notice={
        failure ? (
          <FailureState size="inline" failure={failure} onRetry={retry} />
        ) : waiting ? (
          <span role="status">Searching blockers…</span>
        ) : undefined
      }
      display={values.join(", ")}
      icon={<DesktopIcon name="Ban" size={14} />}
      selected={values}
      disabled={disabled}
      options={[
        ...results.map((ticket) => ({
          value: ticket.reference,
          reference: ticket.reference,
          label: ticket.title,
          icon: (
            <StatusIcon
              status={ticket.status}
              own={ticket.project_status}
              decorative
            />
          ),
        })),
        ...values
          .filter(
            (value) => !results.some((ticket) => ticket.reference === value),
          )
          .map((value) => ({
            value,
            reference: value,
            label: "Selected blocker",
            icon: <DesktopIcon name="Circle" size={14} />,
          })),
      ]}
      onSelect={(value) => {
        if (values.includes(value))
          onChange(values.filter((item) => item !== value));
        else if (results.some((ticket) => ticket.reference === value))
          onChange([...values, value]);
      }}
    />
  );
}
