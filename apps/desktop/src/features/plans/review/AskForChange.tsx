import type { KeyboardEvent } from "react";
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
import { Textarea } from "@/components/ui/textarea";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import type { PlanChangeTarget } from "@/lib/api/plan-reviews";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { useRead } from "@/lib/workspace-reads";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import type { AskDraft } from "./ask-draft";
import { planChangeRouteRead } from "./reads";
import { routeSentence } from "./words";

/** A ticket of the Plan, as far as a request needs it. */
export type Member = { reference: string; title: string; status: string };

/** Your words, and who gets them, before you send. */
export function AskForChange({
  planId,
  members,
  busy,
  draft,
  autoFocus,
  onDraft,
  onSend,
  onCancel,
}: {
  planId: string;
  members: readonly Member[];
  busy: boolean;
  draft: AskDraft | null;
  /** Not for a form that is only coming back with your words. */
  autoFocus: boolean;
  onDraft: (draft: AskDraft) => void;
  onSend: (words: string, target: PlanChangeTarget) => void;
  onCancel: () => void;
}) {
  const types = useWorkflowSetup().value?.ticket_types ?? [];
  const done = members.filter((ticket) => ticket.status === "Done");
  const words = draft?.words ?? "";
  const chosen = draft?.target ?? null;
  const setChosen = (target: PlanChangeTarget) => onDraft({ words, target });
  // A new Bug unless you pick something else.
  const target: PlanChangeTarget = chosen ?? {
    kind: "new",
    ticket_type:
      (types.find((type) => type.name === "Bug") ?? types[0])?.name ?? null,
  };
  const route = useRead(planChangeRouteRead, { planId, target }).value;
  const newType =
    target.kind === "new"
      ? types.find((type) => type.name === target.ticket_type)
      : undefined;
  const send = () => {
    if (!busy && words.trim()) onSend(words, target);
  };

  function keys(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      onCancel();
    } else if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      event.stopPropagation();
      send();
    }
  }

  return (
    <div className="plan-review-ask">
      <Textarea
        autoFocus={autoFocus}
        aria-label="What should change"
        placeholder="What should change?"
        value={words}
        onChange={(event) =>
          onDraft({ words: event.target.value, target: chosen })
        }
        onKeyDown={keys}
      />
      <div className="plan-review-route">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="outline" size="sm">
              {newType && <TicketTypeMark type={newType} iconOnly />}
              {target.kind === "reopen"
                ? `Open ${target.reference} again`
                : `As a new ${newType?.name ?? "ticket"}`}
              <DesktopIcon name="ChevronDown" size={14} />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start">
            <DropdownMenuLabel>Make a ticket</DropdownMenuLabel>
            {types.map((type) => (
              <DropdownMenuItem
                key={type.name}
                onSelect={() =>
                  setChosen({ kind: "new", ticket_type: type.name })
                }
              >
                <TicketTypeMark type={type} />
              </DropdownMenuItem>
            ))}
            <DropdownMenuItem
              onSelect={() => setChosen({ kind: "new", ticket_type: null })}
            >
              Without a type
            </DropdownMenuItem>
            {done.length > 0 && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuLabel>Open again</DropdownMenuLabel>
                {done.map((ticket) => (
                  <DropdownMenuItem
                    key={ticket.reference}
                    onSelect={() =>
                      setChosen({
                        kind: "reopen",
                        reference: ticket.reference,
                      })
                    }
                  >
                    <span className="plan-review-reference">
                      {ticket.reference}
                    </span>
                    <span className="truncate">{ticket.title}</span>
                  </DropdownMenuItem>
                ))}
              </>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
        {route && <p className="plan-review-note">{routeSentence(route)}</p>}
      </div>
      <div className="plan-review-actions">
        <Button variant="ghost" size="sm" onClick={onCancel}>
          Cancel
          <ButtonKeyHint>{shortcutLabel("close")}</ButtonKeyHint>
        </Button>
        <Button
          size="sm"
          disabled={busy || !words.trim()}
          aria-keyshortcuts={ariaKeyShortcuts("dialog-submit-form")}
          onClick={send}
        >
          Ask for a change
          <ButtonKeyHint>{shortcutLabel("dialog-submit-form")}</ButtonKeyHint>
        </Button>
      </div>
    </div>
  );
}
