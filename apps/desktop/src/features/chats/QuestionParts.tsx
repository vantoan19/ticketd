import { useEffect, useId, useRef, type KeyboardEvent } from "react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { NewDesignSkip } from "@/features/artifacts/new-design/NewDesignHold";
import type { RequestPart } from "@/features/chats/client";
import { Check, Pencil } from "@/lib/icons";
import type { PartDraft, PartsDraft } from "@/features/chats/question-drafts";
import {
  openPart,
  partDraft,
  partValues,
} from "@/features/chats/question-parts";
import { attachQuietScroll } from "@/features/tickets/detail-scroll";
import {
  moveRequestChoice,
  requestChoiceIndex,
  requestChoices,
  requestModifierHeld,
} from "@/features/chats/dock-focus";
import "@/features/chats/question-parts.css";

type Answers = { question_id: string; values: string[] }[];

export function QuestionParts({
  chatId,
  parts,
  draft,
  sending,
  onDraft,
  onSend,
  onLeave,
}: {
  chatId?: string;
  parts: RequestPart[];
  draft: PartsDraft | undefined;
  sending: boolean;
  onDraft: (draft: PartsDraft) => void;
  onSend: (answers: Answers) => void;
  onLeave: () => void;
}) {
  const descriptionId = useId();
  const rows = useRef<HTMLDivElement>(null);
  const moved = useRef(false);
  const open = openPart(parts, draft);
  const openId = open?.id;
  useEffect(() => {
    if (!moved.current) return;
    moved.current = false;
    rows.current?.querySelector<HTMLElement>("[data-choice]")?.focus();
  }, [openId]);
  useEffect(() => {
    if (rows.current) return attachQuietScroll(rows.current);
  }, [openId]);
  if (!open) return null;

  const index = parts.indexOf(open);
  const held = partDraft(draft, open.id);
  const chosen = partValues(open, held).length;
  const previous = parts[index - 1];
  // A draft from the previous editor may have left an earlier question empty.
  const next =
    parts[index + 1] ??
    parts.find(
      (part) =>
        part !== open && !partValues(part, partDraft(draft, part.id)).length,
    );
  const written =
    !!held.other.trim() && (open.multi_select || !held.values.length);
  const save = (answer: PartDraft) =>
    onDraft({
      open: open.id,
      answers: { ...draft?.answers, [open.id]: answer },
    });
  const goTo = (part: RequestPart, answers = draft?.answers) => {
    moved.current = true;
    onDraft({ answers: { ...answers }, open: part.id });
  };
  const goOn = (answer = held) => {
    if (sending || !partValues(open, answer).length) return;
    if (next) {
      goTo(next, { ...draft?.answers, [open.id]: answer });
      return;
    }
    if (answer !== held) save(answer);
    onSend(
      parts.map((part) => ({
        question_id: part.id,
        values: partValues(
          part,
          part === open ? answer : partDraft(draft, part.id),
        ),
      })),
    );
  };
  const pick = (id: string, activate = false) => {
    if (sending) return;
    const answer = open.multi_select
      ? {
          ...held,
          values: open.options
            .map((option) => option.id)
            .filter((value) =>
              value === id
                ? !held.values.includes(id)
                : held.values.includes(value),
            ),
        }
      : { ...held, values: [id] };
    if (activate && !open.multi_select) goOn(answer);
    else save(answer);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.shiftKey || requestModifierHeld(event)) return;
    const target = event.target as HTMLElement;
    if (!target.hasAttribute("data-choice")) return;
    const writing = target instanceof HTMLTextAreaElement;
    const list = requestChoices(event.currentTarget);
    const at = list.indexOf(target);
    if (event.key === "Enter") {
      event.preventDefault();
      if (event.repeat) return;
      const option = open.options[at];
      if (option && !held.values.includes(option.id)) {
        pick(option.id, true);
      } else {
        goOn();
      }
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const down = event.key === "ArrowDown";
      if (writing && target.selectionStart !== (down ? target.value.length : 0))
        return;
      event.preventDefault();
      moveRequestChoice(list, at, down ? 1 : -1, onLeave);
    } else if (!writing) {
      const choiceIndex = requestChoiceIndex(event.key);
      if (choiceIndex === undefined) return;
      const choice = list[choiceIndex];
      if (!choice) return;
      event.preventDefault();
      if (event.repeat) return;
      choice.focus();
      const option = open.options[choiceIndex];
      if (option) pick(option.id);
    }
  };

  return (
    <>
      <div
        className="chat-question-part q-scroll"
        key={open.id}
        ref={rows}
        onKeyDown={onKeyDown}
      >
        {open.multi_select && open.options.length > 0 && (
          <p className="chat-request-reason">Choose any that apply.</p>
        )}
        <div className="chat-request-options">
          {open.options.map((option, at) => {
            const selected = held.values.includes(option.id);
            const description = `${descriptionId}-${at}`;
            return (
              <button
                key={option.id}
                type="button"
                className="chat-option"
                data-choice={at}
                aria-pressed={selected}
                aria-disabled={sending || undefined}
                aria-describedby={option.description ? description : undefined}
                aria-keyshortcuts={at < 9 ? String(at + 1) : undefined}
                onClick={() => pick(option.id, parts.length === 1)}
              >
                <span>{option.label}</span>
                {selected ? (
                  <span
                    className="chat-option-marker"
                    data-checked=""
                    aria-hidden="true"
                  >
                    <Check size={12} />
                  </span>
                ) : (
                  at < 9 && <ButtonKeyHint>{at + 1}</ButtonKeyHint>
                )}
                {option.description && (
                  <small id={description} aria-hidden="true">
                    {option.description}
                  </small>
                )}
              </button>
            );
          })}
          <label className="chat-option" data-answer-field="">
            <span
              className="chat-option-marker"
              data-checked={written ? "" : undefined}
              aria-hidden="true"
            >
              {written ? <Check size={12} /> : <Pencil size={12} />}
            </span>
            <Textarea
              data-choice={open.options.length}
              rows={1}
              value={held.other}
              readOnly={sending}
              aria-label={open.options.length ? "Something else" : open.prompt}
              aria-keyshortcuts={
                open.options.length < 9
                  ? String(open.options.length + 1)
                  : undefined
              }
              placeholder={
                open.options.length ? "Something else…" : "Type your answer"
              }
              onChange={(event) =>
                save({
                  other: event.target.value,
                  values: open.multi_select ? held.values : [],
                })
              }
            />
          </label>
        </div>
      </div>
      <div className="chat-request-footer">
        <div className="chat-question-progress">
          {previous && (
            <Button
              type="button"
              size="compact"
              variant="secondary"
              disabled={sending}
              onClick={() => goTo(previous)}
            >
              Back
            </Button>
          )}
          {parts.length > 1 && (
            <span>
              {index + 1} of {parts.length}
            </span>
          )}
          {open.multi_select && <span role="status">{chosen} chosen</span>}
          {chatId &&
            !open.options.some((option) =>
              /^skip$/i.test(option.label.trim()),
            ) && (
              <NewDesignSkip
                chatId={chatId}
                busy={sending}
                onSkip={() => goOn({ values: [], other: "Skip" })}
              />
            )}
        </div>
        <Button
          type="button"
          size="compact"
          busy={sending}
          disabled={!chosen}
          onClick={() => goOn()}
        >
          {next ? "Next question" : "Send answers"}
        </Button>
      </div>
    </>
  );
}
