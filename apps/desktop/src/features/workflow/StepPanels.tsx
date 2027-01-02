/** The two panels beside the line: one status, and where a deleted one's tickets go. */
import { useId, type ReactNode, type Ref } from "react";
import { RadioGroup } from "radix-ui";
import { chooseOnClick } from "./choose-on-click";
import { Button } from "@/components/ui/button";
import { Disclosure } from "@/components/ui/disclosure";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import "@/features/automations/automations.css";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import "@/features/tickets/status-glyph.css";
import { type StatusEdit } from "@/lib/api/project-statuses";
import {
  ticketTagColors,
  type TicketTagColor,
} from "@/lib/api/ticket-tag-groups";
import { plural } from "@/lib/format";
import type { TicketStatus } from "@/lib/statuses";
import "./workflow.css";
import type { Step } from "./steps";

const KINDS: { kind: TicketStatus; line: string }[] = [
  { kind: "Todo", line: "Not started. Ready or blocked." },
  { kind: "In progress", line: "Someone is working on it." },
  { kind: "In review", line: "Waiting for a review." },
  { kind: "Done", line: "Finished. Unblocks other tickets." },
  { kind: "Canceled", line: "Stopped. Unblocks nothing." },
];
export const ColorIcon = ({
  item,
}: {
  item: { kind: TicketStatus; color: TicketTagColor };
}) => (
  <span className="wf-tone" data-color={item.color}>
    <StatusIcon status={item.kind} color={item.color} decorative />
  </span>
);

export function StepSettings({
  project,
  item,
  name,
  refused,
  twins,
  isDefault,
  needed,
  onName,
  onNamed,
  onRevert,
  onChange,
  onDelete,
  starts,
  outcomes,
  who,
  disclosure,
  deleteLabel = "Delete status",
  bare = false,
  about,
}: {
  /** Name, kind and color alone, for a panel that lays out the rest itself. */
  bare?: boolean;
  deleteLabel?: string;
  /** What happens here, for a step that can say it. */
  about?: { value: string; onSave: (about: string) => void };
  starts: ReactNode;
  outcomes?: ReactNode;
  who?: ReactNode;
  disclosure?: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    nameInput: Ref<HTMLInputElement>;
  };
  project: string;
  item: Step;
  name: string;
  refused: string | null;
  twins: boolean;
  isDefault: boolean;
  needed: boolean;
  onName: (text: string) => void;
  onNamed: (how: "enter" | "leave") => void;
  /** Takes back what is being typed; absent when there is nothing to take back. */
  onRevert: (() => void) | undefined;
  onChange: (edit: StatusEdit) => void;
  onDelete: () => void;
}) {
  const id = useId();
  const details = (
    <>
      <label className="flow-panel-section">
        <span>Name</span>
        <Input
          ref={disclosure?.nameInput}
          value={name}
          placeholder="Name this status"
          maxLength={80}
          aria-invalid={refused ? true : undefined}
          aria-describedby={refused ? `${id}-why` : undefined}
          onChange={(event) => onName(event.currentTarget.value)}
          onBlur={() => onNamed("leave")}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing)
              onNamed("enter");
            // Without something to take back, Escape closes the panel.
            if (
              event.key === "Escape" &&
              !event.nativeEvent.isComposing &&
              onRevert
            ) {
              event.stopPropagation();
              onRevert();
            }
          }}
        />
        {refused && (
          <span id={`${id}-why`} className="wf-refused" role="alert">
            {refused}
          </span>
        )}
      </label>
      {about && (
        <label className="flow-panel-section">
          <span>Description</span>
          <Input
            key={about.value}
            defaultValue={about.value}
            placeholder="What happens here?"
            maxLength={80}
            onBlur={(event) => {
              const next = event.currentTarget.value.trim();
              if (next !== about.value.trim()) about.onSave(next);
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.nativeEvent.isComposing)
                event.currentTarget.blur();
            }}
          />
        </label>
      )}
      <div className="flow-panel-section">
        <span id={`${id}-kind`}>Kind</span>
        <RadioGroup.Root
          aria-labelledby={`${id}-kind`}
          value={item.kind}
          onValueChange={(kind) => onChange({ kind: kind as TicketStatus })}
          className="wf-kinds"
        >
          {KINDS.map(({ kind, line }) => (
            <RadioGroup.Item
              key={kind}
              value={kind}
              onFocus={chooseOnClick}
              className="wf-kind"
              disabled={needed && kind !== item.kind}
            >
              <ColorIcon
                item={{
                  kind,
                  color: kind === item.kind ? item.color : "neutral",
                }}
              />
              <span>{kind}</span>
              {kind === item.kind && <small>{line}</small>}
            </RadioGroup.Item>
          ))}
        </RadioGroup.Root>
        {needed && (
          <p className="flow-panel-note">
            {project} needs one {item.kind} status, so this one keeps its kind.
          </p>
        )}
      </div>
      <div className="flow-panel-section">
        <span id={`${id}-color`}>Color</span>
        <RadioGroup.Root
          aria-labelledby={`${id}-color`}
          value={item.color}
          onValueChange={(color) =>
            onChange({ color: color as TicketTagColor })
          }
          className="wf-swatches"
        >
          {ticketTagColors.map((color) => {
            const label = color[0]!.toUpperCase() + color.slice(1);
            return (
              <RadioGroup.Item
                key={color}
                value={color}
                onFocus={chooseOnClick}
                aria-label={label}
                title={label}
                className="wf-swatch wf-tone"
                data-color={color}
              >
                <span />
              </RadioGroup.Item>
            );
          })}
        </RadioGroup.Root>
      </div>
      {twins && (
        <label className="flow-panel-section wf-switch">
          <span>Default for {item.kind}</span>
          <Switch
            size="compact"
            checked={isDefault}
            disabled={isDefault}
            aria-label={`Default for ${item.kind}`}
            onCheckedChange={() => onChange({ default: true })}
          />
          <small>
            Used when only the kind is known, like a drop on a Board with
            several Projects.
          </small>
        </label>
      )}
    </>
  );
  if (bare) return details;
  return (
    <>
      {about?.value && <p className="flow-panel-note">{about.value}</p>}
      {disclosure ? (
        <Disclosure
          iconSize={12}
          label={
            <>
              <span>Name, kind and color</span>
              <span className="text-muted-foreground">{item.kind}</span>
            </>
          }
          open={disclosure.open}
          onOpenChange={disclosure.onOpenChange}
        >
          {details}
        </Disclosure>
      ) : (
        details
      )}
      {outcomes}
      {who}
      {starts}
      <div className="flow-panel-section wf-panel-end">
        <Button variant="ghost" size="sm" disabled={needed} onClick={onDelete}>
          <DesktopIcon name="Trash2" data-icon="inline-start" />
          {deleteLabel}
          {item.tickets > 0 && "…"}
        </Button>
        {needed && (
          <p className="flow-panel-note">
            {project} needs one {item.kind} status.
          </p>
        )}
      </div>
    </>
  );
}

/** The tickets already show where they would go; pick another step here or on the line. */
export function MoveTickets({
  count,
  others,
  to,
  automations,
  onTo,
  onCancel,
  onDelete,
}: {
  count: number;
  others: Step[];
  to: string;
  automations: number;
  onTo: (key: string) => void;
  onCancel: () => void;
  onDelete: () => void;
}) {
  const id = useId();
  return (
    <>
      <div className="flow-panel-section">
        <span id={id}>
          {count === 1 ? "Its ticket moves to" : `Its ${count} tickets move to`}
        </span>
        <RadioGroup.Root
          aria-labelledby={id}
          value={to}
          onValueChange={onTo}
          className="wf-kinds"
        >
          {others.map((item) => (
            <RadioGroup.Item
              key={item.key}
              value={item.key}
              className="wf-kind"
            >
              <ColorIcon item={item} />
              <span className="truncate">{item.name}</span>
            </RadioGroup.Item>
          ))}
        </RadioGroup.Root>
        <p className="flow-panel-note">
          Or click a step.
          {automations > 0 &&
            ` ${plural(automations, "Automation")} here ${automations === 1 ? "pauses" : "pause"} until you pick another step.`}
        </p>
      </div>
      <div className="flow-panel-section wf-panel-foot">
        <Button variant="ghost" size="sm" onClick={onCancel}>
          Cancel
        </Button>
        <Button variant="destructive" size="sm" onClick={onDelete}>
          Move {count} and delete
        </Button>
      </div>
    </>
  );
}
