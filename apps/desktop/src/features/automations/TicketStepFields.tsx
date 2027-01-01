import { useWorkspaceStatusColumns } from "@/features/tickets/workspace-statuses";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import {
  Bell,
  Braces,
  CircleDot,
  MessageSquare,
  Shapes,
  SquarePen,
  Tag,
  X,
} from "@/lib/icons";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Picker } from "@/components/ui/picker";
import { SegmentedControl } from "@/components/ui/segmented-control";
import {
  TEXT_FIELDS,
  textInWords,
  textParts,
  namedStatuses,
  statusText,
  type TextField,
} from "@/features/automations/automation-text";
import {
  automationsClient,
  type AutomationCondition,
  type StepChange,
} from "@/features/automations/client";
import { TypeTargetPick } from "./TriggerPanel";
import type { CardNames } from "./flow-cards";
import type { Project } from "@/lib/api/client";
import { directStatuses } from "@/lib/statuses";

function chipFor(field: TextField): HTMLElement {
  const chip = document.createElement("span");
  chip.className = "flow-field";
  chip.contentEditable = "false";
  chip.dataset.field = field;
  chip.textContent = TEXT_FIELDS[field];
  return chip;
}

/** The text to store for what the box shows: each chip as its reference. */
function stored(node: Node): string {
  return [...node.childNodes]
    .map((child) => {
      if (!(child instanceof HTMLElement)) return child.textContent ?? "";
      if (child.dataset.field) return `{{${child.dataset.field}}}`;
      if (child.tagName === "BR") return "\n";
      // A browser may wrap a typed line in a block of its own.
      return (child.previousSibling ? "\n" : "") + stored(child);
    })
    .join("");
}

/**
 * Text that can hold ticket fields. A field shows as a named chip and is stored
 * as a plain reference. The box keeps its own content while it is edited, so the
 * caret never jumps: mount it with a `key` to show different text.
 */
function FieldText({
  label,
  value,
  hasTicket = true,
  onChange,
}: {
  label: string;
  value: string;
  /** False where the Automation runs without a ticket: no field can be filled in. */
  hasTicket?: boolean;
  onChange: (text: string) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  /** Where the caret last was in the box: a menu takes the selection away. */
  const caret = useRef<Range | null>(null);
  const [initial] = useState(value);
  useLayoutEffect(() => {
    box.current?.replaceChildren(
      ...textParts(initial).map((part) =>
        typeof part === "string" ? part : chipFor(part.field),
      ),
    );
  }, [initial]);
  useEffect(() => {
    const keep = () => {
      const selection = document.getSelection();
      const range = selection?.rangeCount ? selection.getRangeAt(0) : null;
      if (range && box.current?.contains(range.commonAncestorContainer))
        caret.current = range.cloneRange();
    };
    document.addEventListener("selectionchange", keep);
    return () => document.removeEventListener("selectionchange", keep);
  }, []);

  const insert = (field: TextField) => {
    const element = box.current;
    if (!element) return;
    const chip = chipFor(field);
    const at = caret.current;
    if (at && element.contains(at.commonAncestorContainer)) {
      at.deleteContents();
      at.insertNode(chip);
    } else element.append(chip);
    const after = document.createRange();
    after.setStartAfter(chip);
    after.collapse(true);
    caret.current = after;
    onChange(stored(element));
  };
  return (
    <>
      <div
        ref={box}
        className="ui-input flow-text"
        role="textbox"
        aria-multiline="true"
        aria-label={label}
        tabIndex={0}
        // Typed and pasted text stays text: no markup comes in with it.
        contentEditable="plaintext-only"
        onInput={(event) => onChange(stored(event.currentTarget))}
      />
      <div className="flow-text-bar">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="xs">
              <Braces aria-hidden />
              Insert field
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent
            align="end"
            aria-label="Insert field"
            // Back to the text, after the field that was inserted.
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              box.current?.focus();
              const selection = document.getSelection();
              if (!selection || !caret.current) return;
              selection.removeAllRanges();
              selection.addRange(caret.current);
            }}
          >
            {(Object.keys(TEXT_FIELDS) as TextField[]).map((field) => (
              <DropdownMenuItem
                key={field}
                // A run without a ticket has nothing to fill a field from.
                disabled={!hasTicket}
                onSelect={() => insert(field)}
              >
                <Braces aria-hidden="true" />
                {hasTicket ? (
                  TEXT_FIELDS[field]
                ) : (
                  <span className="flow-menu-item-text">
                    {TEXT_FIELDS[field]}
                    <small>Needs a ticket</small>
                  </span>
                )}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </>
  );
}

const CHANGES = [
  {
    value: "add_tag",
    label: "Add a tag",
    icon: <Tag aria-hidden="true" />,
  },
  {
    value: "remove_tag",
    label: "Remove a tag",
    icon: <X aria-hidden="true" />,
  },
  {
    value: "set_status",
    label: "Set the status",
    icon: <CircleDot aria-hidden="true" />,
  },
  {
    value: "set_ticket_type",
    label: "Set the ticket type",
    icon: <Shapes aria-hidden="true" />,
  },
  {
    value: "post_update",
    label: "Post an update",
    icon: <MessageSquare aria-hidden="true" />,
  },
] as const;
const STATUSES = directStatuses.map((status) => ({
  value: status,
  label: status,
  icon: <StatusIcon status={status} decorative />,
}));

export function ChangeTicketFields({
  change,
  automationName,
  projects = [],
  conditions = [],
  names,
  onChange,
}: {
  change: StepChange;
  names?: CardNames | undefined;
  automationName: string;
  projects?: Project[];
  conditions?: AutomationCondition[];
  onChange: (change: StepChange) => void;
}) {
  const id = useId();
  const workspaceStatuses = useWorkspaceStatusColumns();
  const named = namedStatuses(projects, conditions, workspaceStatuses);
  const statusOptions = [
    ...STATUSES,
    ...named.map(({ id, kind, color, label, group }) => ({
      value: id,
      label,
      group,
      icon: <StatusIcon status={kind} color={color} decorative />,
    })),
  ];
  const setStatus = (value: string) => {
    const status = named.find((item) => item.id === value);
    const kind = directStatuses.find((item) => item === value);
    if (status)
      onChange({
        action: "set_status",
        status: status.kind,
        project_status: status.id,
      });
    else if (kind) onChange({ action: "set_status", status: kind });
  };
  const choose = (action: StepChange["action"]) => {
    if (action === change.action) return;
    if (action === "set_status") onChange({ action, status: "Done" });
    else if (action === "set_ticket_type")
      onChange({ action, ticket_type: "" });
    else if (action === "post_update") onChange({ action, text: "" });
    // Add and remove keep the tag when one becomes the other.
    else onChange({ action, tag: "tag" in change ? change.tag : "" });
  };
  return (
    <>
      <div className="flow-panel-section">
        <Picker
          stacked
          label="Change"
          icon={<SquarePen aria-hidden />}
          value={change.action}
          onValueChange={choose}
          options={CHANGES.filter(
            ({ value }) =>
              value !== "set_ticket_type" ||
              value === change.action ||
              names?.workflow?.ticket_types.length,
          )}
        />
      </div>
      {(change.action === "add_tag" || change.action === "remove_tag") && (
        <div className="flow-panel-section">
          <label htmlFor={id}>Tag</label>
          <Input
            id={id}
            placeholder="e.g. needs-fix"
            value={change.tag}
            // Tags are stored in lower case; show the tag as it will be.
            onChange={(event) =>
              onChange({ ...change, tag: event.target.value.toLowerCase() })
            }
          />
        </div>
      )}
      {change.action === "set_status" && (
        <div className="flow-panel-section">
          <Picker
            stacked
            label="Status"
            icon={<StatusIcon status={change.status} decorative />}
            value={change.project_status ?? change.status}
            missingValueLabel={statusText(
              change.status,
              change.project_status,
              projects,
              workspaceStatuses,
              names?.deletedStatuses,
            )}
            onValueChange={setStatus}
            options={statusOptions}
          />
        </div>
      )}
      {change.action === "set_ticket_type" && (
        <div className="flow-panel-section">
          <span aria-hidden="true">Ticket type</span>
          <TypeTargetPick
            label="Ticket type"
            value={change.ticket_type}
            workflow={names?.workflow}
            onChange={(ticket_type) => onChange({ ...change, ticket_type })}
          />
        </div>
      )}
      {change.action === "post_update" && (
        <div className="flow-panel-section">
          <span aria-hidden="true">Update</span>
          <FieldText
            label="Update"
            value={change.text}
            onChange={(text) => onChange({ ...change, text })}
          />
          <p className="flow-panel-note">
            Posted as {automationName}, so you can tell it from your own
            updates.
          </p>
        </div>
      )}
    </>
  );
}

export function NotifyFields({
  text,
  opens,
  automationName,
  eventTag,
  hasTicket,
  onChange,
}: {
  text: string;
  opens: "ticket" | "run";
  automationName: string;
  /** The tag the trigger names, which stands for the event's tag in the preview. */
  eventTag: string | null;
  /** Whether a run of this Automation has a ticket to fill the fields from. */
  hasTicket: boolean;
  onChange: (patch: { text?: string; opens?: "ticket" | "run" }) => void;
}) {
  const previewId = useId();
  /** undefined until the core answers; null while there is no ticket. */
  const [preview, setPreview] = useState<string | null>();
  useEffect(() => {
    let current = true;
    automationsClient.previewText(text, eventTag, hasTicket).then(
      (filled) => current && setPreview(filled),
      // The preview is a convenience; the message itself is unaffected.
      () => current && setPreview(null),
    );
    return () => {
      current = false;
    };
  }, [text, eventTag, hasTicket]);
  return (
    <>
      <div className="flow-panel-section">
        <span aria-hidden="true">Message</span>
        <FieldText
          label="Message"
          value={text}
          hasTicket={hasTicket}
          onChange={(next) => onChange({ text: next })}
        />
      </div>
      <div className="flow-panel-section">
        <span aria-hidden="true">Opens</span>
        <div>
          <SegmentedControl
            aria-label="Opens"
            value={opens}
            onValueChange={(next) => onChange({ opens: next })}
            options={[
              { value: "ticket", label: "The ticket" },
              { value: "run", label: "The run" },
            ]}
          />
        </div>
      </div>
      <div
        className="flow-panel-section"
        role="group"
        aria-labelledby={previewId}
      >
        <span id={previewId}>Preview</span>
        <div className="notify-preview">
          <span className="notify-preview-app">
            <Bell size={14} aria-hidden />
            ticketd
          </span>
          <strong>{automationName}</strong>
          <span>{preview ?? textInWords(text)}</span>
        </div>
        <p className="flow-panel-note">
          {!hasTicket
            ? "This Automation runs without a ticket, so ticket fields stay empty."
            : preview === null
              ? "No ticket to preview it with yet."
              : "With the most recent ticket."}
        </p>
      </div>
    </>
  );
}
