import { useEffect, useRef, useState } from "react";
import { ChoiceList } from "@/components/ui/choice-list";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureCaption } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import {
  Popover,
  PopoverBody,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useWebLinkNavigation } from "@/features/tabs/web-link-routing";
import {
  client,
  type FieldInput,
  type FieldOption,
  type FieldValue,
  type ProjectField,
  type Ticket,
} from "@/lib/api/client";
import {
  describeFailure,
  failureText,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { FIELD_ICONS, optionPill } from "./field-look";
import { fieldWords, formatDay, formatNumber, withScheme } from "./fields";
import { parseDay, parseNumber } from "./fields-editor";
import { MonthGrid } from "./MonthGrid";
import { RailRow } from "./RailSection";
import { TagChoiceIcon } from "./TagChoiceIcon";
import { TicketTagPill } from "./TicketTagPill";
import "./fields.css";

type Props = {
  ticket: Pick<Ticket, "id" | "reference" | "trashed" | "fields">;
  field: ProjectField;
  rail: boolean;
  /** Saves reach the open screens through this. */
  refresh: (returned: Ticket) => Promise<void>;
};

/** A value in the form a save takes; null is empty. */
function inputOf(held: FieldValue | undefined): FieldInput {
  const value = held?.value;
  if (value === undefined) return null;
  if (Array.isArray(value)) return value.map(({ id }) => id);
  return typeof value === "object" ? value.id : value;
}

/** What a saved input reads as, for the message that offers Undo. */
function wordsOf(field: ProjectField, input: FieldInput): string {
  const named = (id: string) =>
    field.options.find((option) => option.id === id)?.name ?? id;
  if (Array.isArray(input)) return input.map(named).join(", ");
  if (input === null) return "";
  if (field.type === "single") return named(String(input));
  if (field.type === "date") return formatDay(String(input));
  if (field.type === "number") return formatNumber(Number(input));
  return input === true ? "Yes" : String(input);
}

function useSave({ ticket, field, refresh }: Props) {
  const line = useStatusLine();
  const { reference } = ticket;
  const write = async (next: FieldInput, expected: FieldInput) =>
    refresh(
      await client.changeTicket(reference, {
        fields: { [field.id]: next },
        expected_fields: { [field.id]: expected },
      }),
    );
  /** Save, then offer Undo. A failure is the caller's to show. */
  const save = async (next: FieldInput, expected: FieldInput) => {
    await write(next, expected);
    const words = wordsOf(field, next);
    line.show({
      message: words
        ? `${field.name} is now ${words}`
        : `Cleared ${field.name} on ${reference}`,
      undo: () => write(expected, next),
    });
  };
  const report = (reason: unknown) => {
    const { title, sentence } = describe(reason, field);
    line.show({ message: `${title}. ${sentence}`, tone: "error" });
  };
  return { save, report };
}

const describe = (reason: unknown, field: ProjectField) =>
  describeFailure(reason, `save ${field.name}`, { readable: true });

/** "Not saved · Retry", with the core's words where they are the news. */
function NotSaved({
  failure,
  onRetry,
}: {
  failure: FailureDescription;
  onRetry: () => void;
}) {
  return (
    <FailureCaption
      detailsVariant="popover"
      detailsIconOnly
      // A refused value or an older one: what to change is in the sentence.
      showSentence={failure.code === "failed" || failure.code === "conflict"}
      // The text stays, so saving again is always possible.
      failure={{ ...failure, action: "retry" }}
      onRetry={onRetry}
    />
  );
}

type Edit = {
  draft: string;
  /** The draft as the box opened. */
  initial: string;
  /** The value being edited; a save refuses to overwrite another. */
  base: FieldInput;
  failure?: FailureDescription;
};

// Boxes left open, by ticket and field, so that leaving the ticket loses no text.
const unsaved = new Map<string, Edit>();

/** Text, numbers and links edit where they stand. */
function InlineValue(props: Props) {
  const { ticket, field, rail } = props;
  const key = `${ticket.id}:${field.id}`;
  const held = ticket.fields?.find(({ id }) => id === field.id);
  const { save, report } = useSave(props);
  const web = useWebLinkNavigation();
  const line = useStatusLine();
  const [edit, setEdit] = useState<Edit | undefined>(() => unsaved.get(key));
  const busy = useRef(false);
  // Where focus goes when the box closes by key, and whether a click opened it.
  const returns = useRef(false);
  const [opened, setOpened] = useState(false);

  function keep(next: Edit | undefined) {
    if (next) unsaved.set(key, next);
    else unsaved.delete(key);
    setEdit(next);
  }
  function close(focus: boolean) {
    returns.current = focus;
    keep(undefined);
  }
  // Asked when a save lands: is the person in this field's box, this one or a later one?
  const there = () =>
    document.activeElement
      ?.closest("[data-field-box]")
      ?.getAttribute("data-field-box") === key;
  async function commit(current: Edit, focus: boolean, base = current.base) {
    if (busy.current) return;
    if (!current.failure && current.draft === current.initial)
      return close(focus);
    const typed = current.draft.trim();
    const next =
      field.type === "number"
        ? parseNumber(current.draft)
        : (field.type === "link" ? withScheme(typed) : typed) || null;
    busy.current = true;
    let newer: Edit | undefined;
    try {
      await save(next, base);
      // No entry: Escape.
      const draft = unsaved.get(key)?.draft;
      if (draft === undefined) return;
      if (draft === current.draft) return close(focus);
      // Text typed since stays, against the value just saved.
      newer = { draft, initial: current.draft, base: next };
      keep(newer);
    } catch (reason) {
      const draft = unsaved.get(key)?.draft;
      if (draft === undefined) return report(reason);
      keep({ ...current, draft, failure: describe(reason, field) });
    } finally {
      busy.current = false;
    }
    // Nobody is there to press Enter.
    if (newer && !there()) await commit(newer, false);
  }

  if (edit)
    return (
      <span
        className="field-edit"
        data-field-box={key}
        onBlur={(event) => {
          // Moving to Retry is not leaving; a failed save waits for the person.
          if (edit.failure || event.currentTarget.contains(event.relatedTarget))
            return;
          void commit(edit, false);
        }}
      >
        <Input
          autoFocus={opened}
          aria-label={field.name}
          aria-invalid={edit.failure ? true : undefined}
          inputMode={
            field.type === "number"
              ? "decimal"
              : field.type === "link"
                ? "url"
                : undefined
          }
          value={edit.draft}
          onChange={(event) =>
            keep({ ...edit, draft: event.currentTarget.value })
          }
          onKeyDown={(event) => {
            if (event.key === "Escape" && !event.nativeEvent.isComposing) {
              event.preventDefault();
              event.stopPropagation();
              close(true);
            }
            if (event.key === "Enter" && !event.nativeEvent.isComposing) {
              event.preventDefault();
              void commit(edit, true);
            }
          }}
        />
        {edit.failure && (
          // The person has seen that it changed, so Retry writes over it.
          <NotSaved
            failure={edit.failure}
            onRetry={() => void commit(edit, true, inputOf(held))}
          />
        )}
      </span>
    );

  const value = held?.value;
  const words = held ? fieldWords(held) : "Empty";
  const row = (
    <RailRow
      ref={(button) => {
        if (!button || !returns.current) return;
        returns.current = false;
        button.focus();
      }}
      aria-label={`${field.name}: ${words}`}
      muted={!held}
      icon={<DesktopIcon name={FIELD_ICONS[field.type]} size={14} />}
      disabled={ticket.trashed}
      readOnly={ticket.trashed}
      onClick={() => {
        // Escape came too late for a save that still runs: its value comes first.
        if (busy.current) return;
        const draft =
          typeof value === "number"
            ? formatNumber(value, undefined, { grouping: false })
            : typeof value === "string"
              ? value
              : "";
        setOpened(true);
        keep({ draft, initial: draft, base: inputOf(held) });
      }}
    >
      {!rail && field.type === "number" && (
        <span className="field-name">{field.name}</span>
      )}
      {words}
    </RailRow>
  );
  if (field.type !== "link" || !rail || typeof value !== "string") return row;
  if (!/^https?:/i.test(value)) return row;
  return (
    <span className="field-link">
      {row}
      <IconButton
        label={`Open ${field.name}`}
        size="icon-compact"
        onClick={(event) =>
          web.openWebLink(value, {
            event,
            onError: (reason) =>
              line.show({
                message: failureText(reason, "open the link"),
                tone: "error",
              }),
          })
        }
      >
        <DesktopIcon name="ArrowUpRight" size={14} />
      </IconButton>
    </span>
  );
}

const down = <DesktopIcon name="ChevronDown" size={12} />;

function DateValue(props: Props) {
  const { ticket, field, rail } = props;
  const held = ticket.fields?.find(({ id }) => id === field.id);
  const day = typeof held?.value === "string" ? held.value : null;
  const { save, report } = useSave(props);
  const [open, setOpen] = useState(false);
  const [edit, setEdit] = useState<Edit>({
    draft: "",
    initial: "",
    base: null,
  });
  // The same two as a running save reads them when it lands.
  const latest = useRef(edit);
  const isOpen = useRef(false);
  const put = (next: Edit) => {
    latest.current = next;
    setEdit(next);
  };
  const show = (next: boolean) => {
    isOpen.current = next;
    setOpen(next);
  };
  // The ticket closed: nobody is there.
  useEffect(() => () => void (isOpen.current = false), []);
  const busy = useRef(false);
  // Escape was pressed, and nothing was typed or picked since.
  const escaped = useRef(false);

  async function commit(next: FieldInput, base = latest.current.base) {
    if (busy.current) return;
    busy.current = true;
    escaped.current = false;
    const sent = latest.current.draft;
    let newer: string | undefined;
    try {
      await save(next, base);
      const saved = next ? formatDay(String(next), { weekday: true }) : "";
      const { draft } = latest.current;
      if (!escaped.current && draft !== sent) newer = draft;
      put({ draft: newer ?? saved, initial: saved, base: next });
      if (newer === undefined && !escaped.current) show(false);
    } catch (reason) {
      if (!escaped.current)
        put({ ...latest.current, failure: describe(reason, field) });
      // A closed popover has nowhere to show it, and one opened after Escape shows another text.
      if (escaped.current || !isOpen.current) report(reason);
    } finally {
      busy.current = false;
    }
    // Nobody is there to press Enter.
    if (newer !== undefined && !isOpen.current)
      await commit(parseDay(newer), next);
  }
  const submit = () => {
    const { draft, initial, failure } = latest.current;
    if (!failure && draft === initial) return show(false);
    void commit(parseDay(draft));
  };

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        show(next);
        const { draft, initial, failure } = latest.current;
        if (next) {
          // A draft that failed to save, or typed during a save, is still here.
          if (failure || (busy.current && !escaped.current)) return;
          const shown = day ? formatDay(day, { weekday: true }) : "";
          put({ draft: shown, initial: shown, base: inputOf(held) });
          return;
        }
        // Clicking away keeps what was typed.
        if (!escaped.current && !failure && draft !== initial)
          void commit(parseDay(draft));
      }}
    >
      <PopoverTrigger asChild>
        <RailRow
          className={rail ? "ticket-rail-field" : undefined}
          aria-label={`${field.name}: ${day ? formatDay(day) : "Empty"}`}
          muted={!day}
          icon={<DesktopIcon name="Calendar" size={14} />}
          disabled={ticket.trashed}
          readOnly={ticket.trashed}
          trailing={rail && !ticket.trashed && down}
        >
          {day ? formatDay(day) : "Empty"}
        </RailRow>
      </PopoverTrigger>
      <PopoverContent
        align={rail ? "end" : "start"}
        variant="form-footer"
        className="w-61"
        aria-label={field.name}
        onEscapeKeyDown={(event) => {
          // An input method's Escape only drops the word being composed.
          if (event.isComposing) return event.preventDefault();
          escaped.current = true;
          put({ draft: "", initial: "", base: null });
        }}
      >
        <MonthGrid
          value={day}
          text={edit.draft}
          onText={(draft) => {
            escaped.current = false;
            put({ ...latest.current, draft });
          }}
          onSubmit={submit}
          onPick={(picked) => {
            // The box says what is being saved, so that Retry sends it.
            const draft = picked ? formatDay(picked, { weekday: true }) : "";
            escaped.current = false;
            put({ ...latest.current, draft });
            void commit(picked);
          }}
        />
        {edit.failure && (
          <PopoverBody>
            <NotSaved
              failure={edit.failure}
              onRetry={() => void commit(parseDay(edit.draft), inputOf(held))}
            />
          </PopoverBody>
        )}
      </PopoverContent>
    </Popover>
  );
}

function ChoiceValue(props: Props) {
  const { ticket, field, rail } = props;
  const many = field.type === "multiple";
  const held = ticket.fields?.find(({ id }) => id === field.id);
  const shown: FieldOption[] = !held
    ? []
    : Array.isArray(held.value)
      ? held.value
      : [held.value as FieldOption];
  const { save, report } = useSave(props);
  const [open, setOpen] = useState(false);
  // Several picks in a row each build on the one before, saved or not.
  const [sending, setSending] = useState<string[]>();
  const queue = useRef<{ value: string[]; done: Promise<void> }>(undefined);
  const chosen = sending ?? shown.map(({ id }) => id);

  function toggle(id: string) {
    const base = queue.current?.value ?? shown.map((option) => option.id);
    const value = base.includes(id)
      ? base.filter((other) => other !== id)
      : [...base, id];
    const entry = {
      value,
      done: (queue.current?.done ?? Promise.resolve())
        .then(() =>
          save(value.length ? value : null, base.length ? base : null),
        )
        .catch(report)
        .finally(() => {
          if (queue.current !== entry) return;
          queue.current = undefined;
          setSending(undefined);
        }),
    };
    queue.current = entry;
    setSending(value);
  }

  const first = shown[0];
  const words = held ? fieldWords(held) : "Empty";
  const chips = many && shown.length > 0;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <RailRow
          className={rail ? "ticket-rail-field" : undefined}
          aria-label={`${field.name}: ${words}`}
          muted={!held}
          disabled={ticket.trashed}
          readOnly={ticket.trashed}
          icon={
            chips ? undefined : !many && first ? (
              <TagChoiceIcon color={first.color} size="picker" />
            ) : (
              <DesktopIcon name={FIELD_ICONS[field.type]} size={14} />
            )
          }
          trailing={rail && !ticket.trashed && !chips && down}
        >
          {chips ? (
            <span className="ticket-context-tags">
              {shown.map((option) => (
                <TicketTagPill
                  key={option.id}
                  tag={optionPill(option)}
                  size="property"
                />
              ))}
            </span>
          ) : (
            words
          )}
        </RailRow>
      </PopoverTrigger>
      <PopoverContent
        align={rail ? "end" : "start"}
        variant="constrained-list"
        data-choices=""
        onEscapeKeyDown={(event) => event.isComposing && event.preventDefault()}
        aria-label={field.name}
      >
        <ChoiceList
          label={field.name}
          searchPlaceholder={`Search ${field.name.toLowerCase()}`}
          selected={many ? chosen : (chosen[0] ?? "")}
          groups={field.options.map((option) => ({
            value: option.id,
            label: option.name,
            icon: <TagChoiceIcon color={option.color} size="picker" />,
          }))}
          onSelect={(id) => {
            if (many) return toggle(id);
            setOpen(false);
            const next = id || null;
            if (next !== inputOf(held)) save(next, inputOf(held)).catch(report);
          }}
          {...(!many && {
            clear: {
              value: "",
              label: `No ${field.name.toLowerCase()}`,
              icon: <DesktopIcon name="X" size={14} />,
            },
          })}
        />
      </PopoverContent>
    </Popover>
  );
}

function CheckboxValue(props: Props) {
  const { ticket, field, rail } = props;
  const ticked = !!ticket.fields?.some(({ id }) => id === field.id);
  const { save, report } = useSave(props);
  // A second click before the save returns would be refused as stale.
  const busy = useRef(false);
  function toggle() {
    if (busy.current) return;
    busy.current = true;
    save(ticked ? null : true, ticked ? true : null)
      .catch(report)
      .finally(() => (busy.current = false));
  }
  return (
    <RailRow
      role="checkbox"
      aria-checked={ticked}
      aria-label={field.name}
      muted={!ticked}
      disabled={ticket.trashed}
      readOnly={ticket.trashed}
      icon={
        <span className="field-check" data-on={ticked || undefined}>
          {ticked && <DesktopIcon name="Check" size={12} />}
        </span>
      }
      onClick={toggle}
    >
      {rail ? (ticked ? "Yes" : "No") : field.name}
    </RailRow>
  );
}

/** One field's value: a row in the rail, a chip in the strip. */
export function TicketFieldValue(props: Props) {
  switch (props.field.type) {
    case "checkbox":
      return <CheckboxValue {...props} />;
    case "date":
      return <DateValue {...props} />;
    case "single":
    case "multiple":
      return <ChoiceValue {...props} />;
    default:
      return <InlineValue {...props} />;
  }
}
