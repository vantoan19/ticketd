import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useId, useState, type RefObject } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  ChatError,
  type DocumentSelection,
  type HistorySelection,
} from "@/features/chats/client";

type Choice = "last_response" | "last_messages" | "all" | "picked";
const RECENT = 6;

/**
 * "Resume in a fresh session": the same Chat continues with a new harness
 * session, started with history the person chooses. Never opened or submitted
 * on its own.
 */
export function ResumeDialog({
  open,
  onOpenChange,
  harness,
  messageCount: all,
  sinceHandover,
  onResume,
  onPickMessages,
  pickReturnFocus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  harness: string;
  messageCount: number;
  /** In a Chat that was handed over, the only messages a new session is given. */
  sinceHandover?: number | undefined;
  onResume: (history: HistorySelection) => Promise<void>;
  /** "Let me pick messages…" hands over to the transcript's pick mode. */
  onPickMessages: () => void;
  pickReturnFocus?: RefObject<HTMLButtonElement | null>;
}) {
  const [choice, setChoice] = useState<Choice>("last_response");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<FailureDescription | null>(null);
  const messageCount = sinceHandover ?? all;
  const recent = Math.min(RECENT, messageCount);
  const choices: { id: Choice; label: string; hint?: string }[] = [
    {
      id: "last_response",
      label: "The last response",
      hint: "Enough for most follow-ups",
    },
    // With no more messages than that, it is the whole conversation: one choice (CH-42).
    ...(recent < messageCount
      ? [
          {
            id: "last_messages" as const,
            label: `Text from the last ${recent} messages`,
          },
        ]
      : []),
    {
      id: "all",
      ...(sinceHandover === undefined
        ? {
            label: "Text from the whole conversation",
            hint: `${messageCount} ${messageCount === 1 ? "message" : "messages"} in this Chat`,
          }
        : {
            label: "Text since the handoff",
            hint: `${messageCount} ${messageCount === 1 ? "message" : "messages"} since then`,
          }),
    },
    { id: "picked", label: "Let me pick messages…" },
  ];
  return (
    <DialogShell
      open={open}
      onOpenChange={onOpenChange}
      {...(pickReturnFocus && { returnFocus: pickReturnFocus })}
      title="Resume in a fresh session"
      primaryLabel="Resume"
      blockedReason={null}
      busy={busy}
      onSubmit={() => {
        if (choice === "picked") {
          onOpenChange(false);
          onPickMessages();
          return;
        }
        setBusy(true);
        onResume(
          choice === "last_messages"
            ? { kind: choice, count: recent }
            : { kind: choice },
        ).then(
          () => {
            setBusy(false);
            onOpenChange(false);
          },
          (reason: unknown) => {
            setBusy(false);
            setError(describeFailure(reason, "resume the Chat"));
          },
        );
      }}
    >
      <p className="chat-dialog-text">
        This Chat continues with a new {harness} session. Choose the history to
        give it.
      </p>
      <fieldset
        className="chat-radios"
        role="radiogroup"
        aria-label="History to give the new session"
      >
        {choices.map((item) => (
          <label key={item.id} className="chat-radio">
            <input
              type="radio"
              name="chat-resume-history"
              checked={choice === item.id}
              onChange={() => setChoice(item.id)}
            />
            <span>
              {item.label}
              {item.hint && <small>{item.hint}</small>}
            </span>
          </label>
        ))}
      </fieldset>
      <p className="chat-fine">
        Selected history includes message text only. Attachment-only messages
        are skipped. Linked tickets and Documents are read fresh.
      </p>
      {error && <FailureAlert size="compact" failure={error} />}
    </DialogShell>
  );
}

/** A Document title suggested from the response's first line. */
function suggestedTitle(text: string) {
  const line = text.split("\n").find((value) => value.trim()) ?? "";
  return line.replace(/^[#>*\-\s]+/, "").slice(0, 80);
}

/** Saves one response, or a plan, through ordinary Document creation; nothing else is copied. */
export function SaveDocumentDialog({
  selection,
  onClose,
  onSave,
}: {
  selection: DocumentSelection;
  onClose: () => void;
  onSave: (title: string) => Promise<void>;
}) {
  const id = useId();
  const plan = selection.kind === "plan";
  const [title, setTitle] = useState(() =>
    suggestedTitle(
      plan ? `Plan: ${selection.steps[0]?.text ?? ""}` : selection.text,
    ),
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<FailureDescription | null>(null);
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Save as Document"
      primaryLabel="Save"
      blockedReason={title.trim() ? null : "Give the Document a title."}
      busy={busy}
      onSubmit={() => {
        setBusy(true);
        onSave(title.trim()).then(onClose, (reason: unknown) => {
          setBusy(false);
          setError(
            describeFailure(reason, "save the Document", {
              readable:
                reason instanceof ChatError &&
                reason.code === "document_source_not_saved",
            }),
          );
        });
      }}
    >
      <div className="flex w-full flex-col gap-2">
        <Label htmlFor={id}>Title</Label>
        <Input
          id={id}
          value={title}
          autoFocus
          onChange={(event) => setTitle(event.target.value)}
        />
      </div>
      <p className="chat-save-hint">
        {plan
          ? "Only completed steps will be checked in the saved plan."
          : "Only this reply will be saved. You can edit it in Documents."}
      </p>
      {error && <FailureAlert size="compact" failure={error} />}
    </DialogShell>
  );
}
