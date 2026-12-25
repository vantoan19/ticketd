import { useReminderTime } from "./use-reminder-time";
import "./properties.css";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ChoiceList, type Choice } from "@/components/ui/choice-list";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverAnchor,
  PopoverBody,
  PopoverContent,
  PopoverDescription,
  PopoverFooter,
  PopoverHeader,
  PopoverTitle,
  PopoverTrigger,
} from "@/components/ui/popover";
import { useTicketCommands } from "@/app/use-ticket-commands";
import type { TicketCommandScope } from "@/lib/ticket-command-actions";
import type { Project, Ticket } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { StatusIcon } from "./StatusIcon";
import { Duplicates } from "./Duplicates";
import { ConfirmLeaveDuplicate } from "./ConfirmLeaveDuplicate";
import { ReminderDateTime } from "./ReminderDateTime";
import { localValue } from "./reminder-time";
import { reminderPresets } from "./reminder-presets";
import { TagChoiceIcon } from "./TagChoiceIcon";

/** Chip and palette share the same options, mutation, safeguards and Undo controller. */
export function TicketCommandPicker({
  ticket,
  projects,
  plans,
  refresh,
  scope,
  trigger,
  open: controlledOpen,
  onOpenChange,
  anchorOnly = false,
}: {
  ticket: Ticket;
  projects: Project[];
  plans: Plan[];
  refresh: (returned?: Ticket) => Promise<void>;
  scope: TicketCommandScope;
  trigger: ReactNode;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  anchorOnly?: boolean;
}) {
  const [ownOpen, setOwnOpen] = useState(false);
  const open = controlledOpen ?? ownOpen;
  const [query, setQuery] = useState("");
  const [custom, setCustom] = useState(false);
  const [draft, setDraft] = useState("");
  const [occurrence, setOccurrence] = useState("");
  const [planMove, setPlanMove] = useState<{ id: string; name: string } | null>(
    null,
  );
  const cancelMove = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (planMove) cancelMove.current?.focus({ preventScroll: true });
  }, [planMove]);
  const returnFocus = useRef<HTMLElement | null>(null);
  function setOpen(next: boolean) {
    setOwnOpen(next);
    onOpenChange?.(next);
    if (!next) {
      setQuery("");
      setCustom(false);
      setPlanMove(null);
    }
  }
  const actions = useTicketCommands({
    reference: ticket.reference,
    initialTicket: ticket,
    open,
    scope,
    query,
    projects,
    plans,
    keepTagPickerOpen: true,
    close: () => setOpen(false),
    refresh,
  });
  const time = useReminderTime(draft, occurrence);
  const instants = time.instants;
  function choose(value: string) {
    if (scope === "Plan" && ticket.plan_id && value !== ticket.plan_id) {
      const destination = actions.options.find(
        (option) => option.value === value,
      );
      if (destination) setPlanMove({ id: value, name: destination.label });
    } else if (scope === "Plan" && value === (ticket.plan_id ?? "")) {
      setOpen(false);
    } else if (scope === "Reminder" && value === "custom") {
      setCustom(true);
      setDraft(
        localValue(
          actions.due
            ? new Date(actions.due)
            : reminderPresets(new Date()).find((p) => p.key === "tomorrow")!.at,
        ),
      );
      setOccurrence("");
    } else void actions.apply(value);
  }
  const selected =
    scope === "Status"
      ? ticket.status
      : scope === "Project"
        ? (ticket.project_id ?? "")
        : scope === "Plan"
          ? (ticket.plan_id ?? "")
          : scope === "Tags"
            ? actions.options
                .filter((option) => option.selected)
                .map((option) => option.value)
            : undefined;
  const actionError = actions.error && (
    <div className="ticket-command-custom">
      <span role="alert">{actions.error}</span>
      {actions.retry && (
        <Button
          variant="link"
          size="xs"
          disabled={actions.pending || actions.blocked}
          onClick={actions.retry}
        >
          Retry
        </Button>
      )}
    </div>
  );
  return (
    <>
      <Popover open={open} onOpenChange={setOpen}>
        <span
          ref={(element) => {
            returnFocus.current = element?.querySelector("button") ?? null;
          }}
          className="ticket-command-anchor"
        >
          {anchorOnly ? (
            <PopoverAnchor asChild>
              <span>{trigger}</span>
            </PopoverAnchor>
          ) : (
            <PopoverTrigger asChild>{trigger}</PopoverTrigger>
          )}
        </span>
        <PopoverContent
          variant={custom || planMove ? "form-footer" : "constrained-list"}
          data-pin-search={scope === "Tags" || undefined}
          align="start"
          data-choices=""
          aria-label={`${scope} choices`}
          onFocusOutside={(event) => {
            const target = event.detail.originalEvent.target;
            if (
              anchorOnly &&
              target instanceof Element &&
              target.closest('[role="menu"]')
            )
              event.preventDefault();
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            returnFocus.current?.focus({ preventScroll: true });
          }}
        >
          <span className="sr-only" role="status">
            {scope} of {ticket.reference}
          </span>
          {planMove ? (
            <>
              <PopoverBody>
                <PopoverHeader>
                  <PopoverTitle>
                    {planMove.id
                      ? "Move to another Plan?"
                      : "Remove from Plan?"}
                  </PopoverTitle>
                  <PopoverDescription>
                    {ticket.reference} will no longer appear in{" "}
                    {plans.find((plan) => plan.id === ticket.plan_id)?.name ??
                      ticket.plan_id}
                    .{planMove.id && ` It will appear in ${planMove.name}.`}
                  </PopoverDescription>
                </PopoverHeader>
                {actionError}
              </PopoverBody>
              <PopoverFooter
                trailing={
                  <>
                    <Button
                      ref={cancelMove}
                      type="button"
                      size="compact"
                      variant="ghost"
                      disabled={actions.pending}
                      onClick={() => setOpen(false)}
                    >
                      Cancel
                    </Button>
                    <Button
                      type="button"
                      size="compact"
                      busy={actions.pending}
                      disabled={actions.blocked}
                      onClick={() => void actions.apply(planMove.id)}
                    >
                      {planMove.id ? "Move ticket" : "Remove from Plan"}
                    </Button>
                  </>
                }
              />
            </>
          ) : custom ? (
            <>
              <PopoverBody>
                <div className="grid gap-3">
                  <Button
                    type="button"
                    size="compact"
                    variant="ghost"
                    onClick={() => setCustom(false)}
                  >
                    Back to reminders
                  </Button>
                  <ReminderDateTime
                    reference={ticket.reference}
                    draft={draft}
                    occurrence={occurrence}
                    pending={actions.pending || actions.blocked}
                    past={time.past}
                    onDraft={(value) => {
                      setDraft(value);
                      setOccurrence("");
                    }}
                    onOccurrence={setOccurrence}
                  />
                  {actionError}
                </div>
              </PopoverBody>
              <PopoverFooter
                leading={
                  actions.due ? (
                    <Button
                      type="button"
                      size="compact-caption"
                      variant="ghost"
                      disabled={actions.pending || actions.blocked}
                      onClick={() => void actions.apply("dismiss")}
                    >
                      Dismiss reminder
                    </Button>
                  ) : undefined
                }
                trailing={
                  <Button
                    type="button"
                    size="compact"
                    disabled={
                      actions.pending ||
                      actions.blocked ||
                      time.past ||
                      instants.length === 0 ||
                      (instants.length > 1 && !occurrence)
                    }
                    onClick={() => {
                      const selected = time.selectForSubmit();
                      if (selected)
                        void actions.apply("custom", false, selected);
                    }}
                  >
                    <DesktopIcon
                      name="Bell"
                      size="inherit"
                      data-icon="inline-start"
                    />
                    Set reminder
                  </Button>
                }
              />
            </>
          ) : (
            <TicketPropertyChoices
              scope={scope}
              selected={selected ?? []}
              disabled={actions.pending || actions.blocked}
              options={actions.options.map((option) => ({
                ...option,
                ...(scope === "Status" && {
                  icon: <StatusIcon status={option.value} decorative />,
                }),
                ...(scope === "Project" && {
                  icon:
                    option.value === "" ? (
                      <DesktopIcon name="FolderDashed" size="inherit" />
                    ) : (
                      <DesktopIcon name="Folder" size="inherit" />
                    ),
                }),
                ...(scope === "Plan" && {
                  icon:
                    option.value === "" ? (
                      <DesktopIcon name="X" size="inherit" />
                    ) : (
                      <DesktopIcon name="Layers" size="inherit" />
                    ),
                }),
                ...(scope === "Reminder" && {
                  icon:
                    option.value === "custom" ? (
                      <DesktopIcon name="CalendarClock" size="inherit" />
                    ) : option.value === "dismiss" ? (
                      <DesktopIcon name="BellOff" size="inherit" />
                    ) : (
                      <DesktopIcon name="Clock" size="inherit" />
                    ),
                }),
                ...(option.change && {
                  icon: (
                    <TagChoiceIcon
                      size="picker"
                      color={option.color ?? "neutral"}
                      icon={option.artwork ?? null}
                      empty={
                        option.change.kind === "group" &&
                        option.change.next === null
                      }
                    />
                  ),
                }),
              }))}
              onSelect={choose}
              query={query}
              onQueryChange={setQuery}
              {...(actions.projectHint && {
                empty: (
                  <span>
                    No matches
                    <span className="block text-xs">{actions.projectHint}</span>
                  </span>
                ),
              })}
            />
          )}
          {!custom && !planMove && actionError}
        </PopoverContent>
      </Popover>
      {actions.duplicate && (
        <Duplicates
          ticket={ticket}
          refresh={refresh}
          open
          onOpenChange={actions.setDuplicate}
          title={`Mark ${ticket.reference} as a duplicate`}
          description="Choose the canonical ticket and review what points at this ticket."
          returnFocus={returnFocus}
        />
      )}
      <ConfirmLeaveDuplicate
        canonical={ticket.duplicate_of ?? ""}
        status={actions.leaving}
        returnFocus={returnFocus}
        onCancel={() => actions.setLeaving(null)}
        onConfirm={(status) => {
          actions.setLeaving(null);
          void actions.apply(status, true);
        }}
      />
    </>
  );
}

/** How many rows a picker shows before it scrolls. */
const MENU_ROWS = 11;

/** Shared choice presentation for persisted ticket properties and unpublished drafts. */
export function TicketPropertyChoices({
  scope,
  options,
  selected,
  disabled = false,
  onSelect,
  onCreate,
  query,
  onQueryChange,
  notice,
  empty,
}: {
  notice?: ReactNode;
  empty?: ReactNode;
  query?: string;
  onQueryChange?: (query: string) => void;
  scope: string;
  options: Choice[];
  selected: string | readonly string[];
  disabled?: boolean;
  onSelect: (value: string) => void;
  onCreate?: (value: string) => void;
}) {
  // "No project" stays when the search finds no project.
  const typed = query?.trim() ?? "";
  const unmatched =
    scope === "Project" &&
    typed !== "" &&
    options.every((option) => option.value === "");
  const clear =
    options.find((option) => option.value === "") ??
    (unmatched ? { value: "", label: "No project" } : undefined);
  // The tags that are on come first in a long list, so they are not lost in it.
  // The set is taken once per opening: a toggle never reorders the rows.
  const [onAtOpen] = useState(
    () => new Set(typeof selected === "string" ? [] : selected),
  );
  const rows = options.filter((option) => option.value !== "");
  const first =
    scope === "Tags" && !typed && rows.length > MENU_ROWS
      ? rows.filter(
          (option) =>
            onAtOpen.has(option.value) && !option.value.startsWith("empty:"),
        )
      : [];
  const ordered = [
    ...first.map((option) => ({
      ...option,
      group: "On this ticket",
      groupId: "on-ticket",
      groupCount: first.length,
    })),
    ...rows.filter((option) => !first.includes(option)),
  ];
  const fallbackIcon =
    scope === "Project" ? (
      <DesktopIcon name="Folder" size="inherit" />
    ) : scope === "Plan" ? (
      <DesktopIcon name="Layers" size="inherit" />
    ) : undefined;
  return (
    <ChoiceList
      label={`${scope} choices`}
      {...(notice !== undefined && { notice })}
      {...(empty !== undefined && { empty })}
      searchPlaceholder={`Search ${scope.toLowerCase()}…`}
      selected={selected}
      {...(query !== undefined && { query })}
      {...(onQueryChange && { onQueryChange })}
      {...(unmatched && {
        unmatched: empty ?? `No projects match “${typed}”.`,
      })}
      groups={ordered.map((option) => ({
        ...option,
        ...(!option.icon && fallbackIcon && { icon: fallbackIcon }),
        disabled: disabled || (option.disabled ?? false),
      }))}
      {...(clear && {
        clear: {
          ...clear,
          ...(!clear.icon && {
            icon: (
              <DesktopIcon
                name={scope === "Project" ? "FolderDashed" : "X"}
                size="inherit"
              />
            ),
          }),
          disabled,
        },
      })}
      {...(onCreate && { create: onCreate })}
      onSelect={onSelect}
    />
  );
}
