import { requestNewTicket } from "@/features/tickets/new-ticket-request";
import {
  useEffect,
  useId,
  useRef,
  useState,
  type DragEventHandler,
  type KeyboardEventHandler,
  type RefCallback,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { ContextMenuItem } from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { browserClient } from "@/lib/api/browser";
import { TodayTicketCopy } from "./TodayTicketCopy";
import { TodayTicketDetails } from "./TodayTicketDetails";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { nextDate } from "./today-date";
import { TodayScheduleChoices } from "./TodayScheduleChoices";
import type { TodayBucket, TodayRow } from "@/lib/api/today";

type Edit = { words?: string; note?: string };

export function TodayTodo({
  row,
  day,
  deviceId,
  expanded,
  disabled,
  busy,
  error,
  give,
  giveStatus,
  titleRef,
  onToggle,
  onClose,
  onKeyDown,
  onTick,
  onRestore,
  onEdit,
  onRemove,
  planned,
  onSchedule,
  onDeleteReminder,
  onOpenRecord,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDrop,
}: {
  row: TodayRow;
  day: string;
  deviceId?: string | undefined;
  expanded: boolean;
  disabled: boolean;
  busy: boolean;
  error: string | undefined;
  give?: ReactNode;
  giveStatus?: ReactNode;
  titleRef: RefCallback<HTMLButtonElement>;
  onToggle: () => void;
  onClose: () => void;
  onKeyDown: KeyboardEventHandler<HTMLButtonElement>;
  onTick: () => void;
  onRestore: (() => void) | undefined;
  onEdit: (fields: Edit) => Promise<boolean>;
  onRemove: () => void;
  planned: boolean;
  onSchedule: (day: TodayBucket) => void;
  onDeleteReminder: (() => void) | undefined;
  onOpenRecord: (() => void) | undefined;
  onDragStart: DragEventHandler;
  onDragEnd: DragEventHandler;
  onDragOver: DragEventHandler<HTMLLIElement>;
  onDrop: DragEventHandler<HTMLLIElement>;
}) {
  const { todo, source, tick, reminder } = row;
  const reminderTime =
    reminder &&
    new Intl.DateTimeFormat(undefined, {
      hour: "numeric",
      minute: "2-digit",
    }).format(new Date(reminder.due_at));
  const title = source.title;
  const recordLabel =
    todo.target.type === "record"
      ? (
          {
            ticket: "Ticket",
            plan: "Plan",
            chat: "Chat",
            document: "Document",
            artifact: "Artifact",
            whiteboard: "Whiteboard",
          } as const
        )[todo.target.kind]
      : null;
  const sourceLabel =
    source.trashed || source.missing
      ? null
      : source.archived
        ? `${recordLabel} archived`
        : source.status === "Canceled" || source.status === "Duplicate"
          ? source.status
          : recordLabel === "Ticket"
            ? source.reference
            : recordLabel;
  const finished = Boolean(tick?.done);
  const primaryDay = planned ? day : nextDate(day);
  const primaryLabel = planned ? "Do today" : "Do tomorrow";
  const [scheduleOpen, setScheduleOpen] = useState(false);
  const externalDone =
    !reminder && source.externally_owned && source.status === "Done";
  const date = typeof todo.bucket === "object" ? todo.bucket.date : null;
  const carry =
    date && date < day && !finished
      ? `Left from ${new Intl.DateTimeFormat(undefined, { weekday: "long", timeZone: "UTC" }).format(new Date(`${date}T12:00:00Z`))}`
      : null;
  const actor = todo.origin.actor;
  const attribution =
    finished && source.status === "Done" && todo.delegation
      ? "Finished by " + todo.delegation.agent_label
      : actor && actor !== "Person"
        ? "Added by " + actor
        : null;
  const delegated = todo.delegation;
  const remoteAnswer =
    delegated?.answered && delegated.device_id !== deviceId
      ? "Answer on " + delegated.device_label
      : null;
  const device = todo.origin.device_label;
  const sourceDescription = useId();
  const editId = useId();
  const titleEditor = useRef<HTMLTextAreaElement>(null);
  const noteEditor = useRef<HTMLTextAreaElement>(null);
  const editable = expanded && !reminder?.standalone;
  const currentWords =
    todo.target.type === "text" ? todo.target.words : undefined;
  const [draft, setDraft] = useState<{
    initialWords: string | undefined;
    initialNote: string;
    words: string;
    note: string;
  }>();
  if (editable && !draft) {
    const note = todo.note ?? "";
    setDraft({
      initialWords: currentWords,
      initialNote: note,
      words: currentWords ?? "",
      note,
    });
  } else if (!editable && draft) {
    setDraft(undefined);
  }
  const editingTitle = editable && draft?.initialWords !== undefined;
  const canEdit = !disabled && !finished;
  const dirty = Boolean(
    draft &&
    ((draft.initialWords !== undefined &&
      draft.words.trim() !== draft.initialWords) ||
      draft.note.trim() !== draft.initialNote),
  );
  const invalidTitle = editingTitle && !draft?.words.trim();
  useEffect(() => {
    if (editable && canEdit)
      (titleEditor.current ?? noteEditor.current)?.focus({
        preventScroll: true,
      });
  }, [editable, canEdit]);
  let unavailable: string | null = null;
  if (source.missing && todo.target.type === "record") {
    unavailable =
      todo.target.kind === "chat"
        ? `This Chat is on ${device || "another computer"}`
        : device
          ? `Hasn’t arrived from ${device} yet`
          : "Hasn’t arrived by sync yet";
  }
  const link = (unavailable ? "" : title)
    .match(/https?:\/\/[^\s<>"\u201c\u201d]+/i)?.[0]
    ?.replace(/[.,;!?]+$/, "");
  const [linkError, setLinkError] = useState(false);
  const remove = todo.target.type === "text" ? "Delete" : "Take off Today";
  const actionDisabled = disabled || busy;
  const canTick = !externalDone && todo.bucket !== "later";

  function openLink() {
    if (!link) return;
    setLinkError(false);
    void browserClient.openExternalUrl(link).catch(() => setLinkError(true));
  }

  function openSchedule() {
    if (!expanded) onToggle();
    setScheduleOpen(true);
  }

  function createTicket() {
    requestNewTicket({ title, body: todo.note ?? "", todayRow: todo.id });
  }

  function rowKeys(event: React.KeyboardEvent<HTMLLIElement>) {
    if (event.key === "Escape" && expanded) {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }
  }

  return (
    <ContextMenuTarget
      label={`${title} actions`}
      indicators={Boolean(give)}
      menu={() => (
        <>
          {onOpenRecord ? (
            <ContextMenuItem onSelect={onOpenRecord}>
              Open {recordLabel === "Ticket" ? "ticket" : recordLabel}
            </ContextMenuItem>
          ) : (
            <ContextMenuItem onSelect={onToggle}>
              {expanded
                ? "Close to-do"
                : currentWords !== undefined && canEdit && !busy
                  ? "Edit"
                  : "Open to-do"}
            </ContextMenuItem>
          )}
          {link && (
            <ContextMenuItem onSelect={openLink}>Open link</ContextMenuItem>
          )}
          {canTick && (
            <ContextMenuItem disabled={actionDisabled} onSelect={onTick}>
              {finished ? "Not done" : "Tick"}
            </ContextMenuItem>
          )}
          {onRestore && (
            <ContextMenuItem disabled={actionDisabled} onSelect={onRestore}>
              Restore
            </ContextMenuItem>
          )}
          {give}
          {!finished && (
            <>
              <ContextMenuItem
                disabled={actionDisabled}
                onSelect={() => onSchedule({ date: primaryDay })}
              >
                {primaryLabel}
              </ContextMenuItem>
              <ContextMenuItem
                disabled={actionDisabled}
                onSelect={openSchedule}
              >
                Another day
              </ContextMenuItem>
              {currentWords !== undefined && (
                <ContextMenuItem
                  disabled={actionDisabled}
                  onSelect={createTicket}
                >
                  Create ticket from this
                </ContextMenuItem>
              )}
            </>
          )}
          {source.reference && (
            <TodayTicketCopy reference={source.reference} title={title} />
          )}
          {!finished && onDeleteReminder && (
            <ContextMenuItem
              disabled={actionDisabled}
              onSelect={onDeleteReminder}
            >
              Delete reminder
            </ContextMenuItem>
          )}
          {!finished && !reminder?.standalone && (
            <ContextMenuItem disabled={actionDisabled} onSelect={onRemove}>
              {remove}
            </ContextMenuItem>
          )}
        </>
      )}
    >
      <li
        className="relative after:absolute after:inset-x-0 after:bottom-0 after:ms-9 after:border-b after:border-(--group-hairline)"
        data-arrive="row"
        onKeyDown={rowKeys}
        onDragOver={finished ? undefined : onDragOver}
        onDrop={finished ? undefined : onDrop}
      >
        <div className="today-row-main today-task">
          {!canTick ? (
            <span />
          ) : (
            <Button
              type="button"
              size="icon-sm"
              variant="ghost"
              className="justify-self-center [&_svg]:size-5.5"
              role="checkbox"
              aria-checked={finished}
              aria-label={`${finished ? "Untick" : "Tick"} ${title}`}
              aria-disabled={disabled || busy}
              onClick={() => {
                if (!disabled && !busy) onTick();
              }}
            >
              <DesktopIcon
                name={finished ? "CheckSquare" : "Square"}
                size="inherit"
              />
            </Button>
          )}
          {editingTitle && draft ? (
            <textarea
              ref={titleEditor}
              form={editId}
              aria-label={`Edit ${title}`}
              className="today-inline field-sizing-content min-w-0 resize-none rounded-sm bg-transparent py-2 text-sm font-medium"
              rows={Math.min(4, draft.words.split("\n").length)}
              value={draft.words}
              readOnly={!canEdit || busy}
              onChange={(event) =>
                setDraft({ ...draft, words: event.currentTarget.value })
              }
              onKeyDown={(event) => {
                if (
                  event.key !== "Enter" ||
                  event.shiftKey ||
                  event.nativeEvent.isComposing
                )
                  return;
                event.preventDefault();
                event.currentTarget.form?.requestSubmit();
              }}
            />
          ) : (
            <button
              type="button"
              className="min-w-0 rounded-sm py-2 text-left text-sm focus-visible:ring-2 focus-visible:ring-ring"
              ref={titleRef}
              aria-label={title}
              aria-describedby={unavailable ? sourceDescription : undefined}
              aria-expanded={expanded}
              aria-keyshortcuts="ArrowUp ArrowDown Space Alt+ArrowUp Alt+ArrowDown Escape"
              onClick={onToggle}
              onKeyDown={onKeyDown}
              draggable={!finished && !disabled && !busy && !expanded}
              onDragStart={onDragStart}
              onDragEnd={onDragEnd}
            >
              <span
                className={
                  expanded
                    ? "block whitespace-pre-wrap wrap-anywhere"
                    : "line-clamp-2 wrap-anywhere"
                }
              >
                {title}
              </span>
              {unavailable && (
                <span
                  id={sourceDescription}
                  className="block text-xs text-muted-foreground"
                >
                  {unavailable}
                </span>
              )}
              {(sourceLabel ||
                carry ||
                reminderTime ||
                attribution ||
                remoteAnswer ||
                (todo.note && !expanded)) && (
                <span className="mt-0.5 block truncate text-ui leading-(--text-ui-line) text-muted-foreground">
                  {[
                    sourceLabel,
                    carry,
                    reminderTime ? `Reminder at ${reminderTime}` : null,
                    attribution,
                    remoteAnswer,
                    expanded ? null : todo.note,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              )}
            </button>
          )}
          <div className="flex items-center gap-2">
            {give && !expanded && <div className="hidden sm:block">{give}</div>}
            {!planned && !finished && !expanded && (
              <Button
                type="button"
                variant="ghost"
                size="compact"
                className="-me-2.5 hidden shrink-0 lg:inline-flex"
                disabled={disabled || busy}
                onClick={() => onSchedule({ date: primaryDay })}
                aria-label={`Do ${title} tomorrow`}
              >
                Do tomorrow
              </Button>
            )}
            {planned && !finished && (
              <Button
                variant="ghost"
                size="sm"
                className="shrink-0"
                disabled={disabled || busy}
                onClick={() => onSchedule({ date: day })}
              >
                Do today
              </Button>
            )}
            {link && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                aria-label={`Open link in ${title}`}
                onClick={openLink}
              >
                Open link
              </Button>
            )}
            {!finished && !disabled && !expanded && (
              <span
                className="today-row-handle text-muted-foreground"
                draggable={!busy}
                onDragStart={onDragStart}
                onDragEnd={onDragEnd}
              >
                <DesktopIcon name="GripVertical" size={14} />
              </span>
            )}
            <button
              type="button"
              className="today-disclosure rounded-sm p-1 text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring"
              aria-label={`${expanded ? "Close" : "Open"} ${title}`}
              aria-expanded={expanded}
              onClick={onToggle}
            >
              <DesktopIcon
                name={expanded ? "ChevronUp" : "ChevronDown"}
                size={14}
              />
            </button>
          </div>
        </div>
        {expanded && (
          <div className="today-row-details pb-5">
            {source.reference && !source.trashed && !source.missing && (
              <TodayTicketDetails reference={source.reference} />
            )}
            {draft && editable && (
              <form
                id={editId}
                className="space-y-2"
                onSubmit={async (event) => {
                  event.preventDefault();
                  if (!canEdit || busy || invalidTitle) return;
                  const words = draft.words.trim();
                  const fields = {
                    ...(draft.initialWords !== undefined &&
                      words !== draft.initialWords && { words }),
                    ...(draft.note.trim() !== draft.initialNote && {
                      note: draft.note,
                    }),
                  };
                  if (!dirty || (await onEdit(fields))) onClose();
                }}
              >
                <textarea
                  ref={noteEditor}
                  aria-label={`Note for ${title}`}
                  className="today-inline block w-full resize-y rounded-sm bg-transparent py-1 text-sm"
                  rows={1}
                  placeholder="Add a note"
                  value={draft.note}
                  readOnly={!canEdit || busy}
                  onChange={(event) =>
                    setDraft({ ...draft, note: event.currentTarget.value })
                  }
                />
                {canEdit && dirty && (
                  <Button
                    type="submit"
                    size="sm"
                    variant="outline"
                    aria-label={`Save ${title}`}
                    aria-disabled={busy || invalidTitle}
                  >
                    Save
                  </Button>
                )}
              </form>
            )}
            <div className="mt-2 flex flex-wrap items-center gap-2">
              {give}
              {onRestore && (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={onRestore}
                  disabled={disabled || busy}
                >
                  Restore
                </Button>
              )}
              {onOpenRecord && (
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  onClick={onOpenRecord}
                  aria-label={`Open ${recordLabel?.toLowerCase()} for ${title}`}
                >
                  Open {recordLabel === "Ticket" ? "ticket" : recordLabel}
                </Button>
              )}
              {!finished && (
                <>
                  {!planned && (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={disabled || busy}
                      onClick={() => onSchedule({ date: primaryDay })}
                      aria-label={`Do ${title} tomorrow`}
                    >
                      Do tomorrow
                    </Button>
                  )}
                  <Popover open={scheduleOpen} onOpenChange={setScheduleOpen}>
                    <PopoverTrigger asChild>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={disabled || busy}
                      >
                        Another day <DesktopIcon name="ChevronDown" size={14} />
                      </Button>
                    </PopoverTrigger>
                    <PopoverContent className="w-auto" align="start">
                      <TodayScheduleChoices
                        day={day}
                        onSchedule={(bucket) => {
                          setScheduleOpen(false);
                          onSchedule(bucket);
                        }}
                      />
                    </PopoverContent>
                  </Popover>
                  {onDeleteReminder && (
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      disabled={disabled || busy}
                      onClick={onDeleteReminder}
                    >
                      Delete reminder
                    </Button>
                  )}
                  {!reminder?.standalone && (
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      className="ml-auto"
                      disabled={disabled || busy}
                      onClick={onRemove}
                      aria-label={`${remove} ${title}`}
                    >
                      {remove}
                    </Button>
                  )}
                </>
              )}
            </div>
          </div>
        )}
        {giveStatus && (
          <div className="today-row-details pb-2">{giveStatus}</div>
        )}
        {(error || linkError) && (
          <p
            role="alert"
            className="today-row-details pb-2 text-sm text-destructive"
          >
            {error ?? "Couldn’t open the link."}
          </p>
        )}
      </li>
    </ContextMenuTarget>
  );
}
