import { useEffect, useRef, type KeyboardEvent } from "react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import type { RequestPart } from "@/features/chats/client";
import { Check } from "@/lib/icons";
import type { PartDraft, PartsDraft } from "@/features/chats/question-drafts";
import {
  openPart,
  partDraft,
  partValues,
} from "@/features/chats/question-parts";
import "@/features/chats/question-parts.css";

type Answers = { question_id: string; values: string[] }[];

/**
 * A question with several parts, or one that allows several answers. One part is
 * open; an answered part folds into a line. Nothing is sent until every part has
 * an answer.
 */
export function QuestionParts({
  parts,
  draft,
  sending,
  onDraft,
  onSend,
  onLeave,
}: {
  parts: RequestPart[];
  draft: PartsDraft | undefined;
  sending: boolean;
  onDraft: (draft: PartsDraft) => void;
  onSend: (answers: Answers) => void;
  /** ↓ from the last choice: focus goes back to the message box. */
  onLeave: () => void;
}) {
  const openRow = useRef<HTMLLIElement>(null);
  /** Set when the person moves to another part, which then takes the focus. */
  const moved = useRef(false);
  const open = openPart(parts, draft);
  const openId = open?.id;
  useEffect(() => {
    if (!moved.current) return;
    moved.current = false;
    openRow.current?.querySelector<HTMLElement>("[data-choice]")?.focus();
  }, [openId]);
  if (!open) return null;

  const held = partDraft(draft, open.id);
  const chosen = partValues(open, held).length;
  const rest = parts.filter(
    (part) =>
      part !== open && !partValues(part, partDraft(draft, part.id)).length,
  );
  // The next unanswered part after this one, or the first one left behind.
  const next =
    rest.find((part) => parts.indexOf(part) > parts.indexOf(open)) ?? rest[0];
  // Whether what is written counts as one of the answers.
  const written =
    !!held.other.trim() && (open.multi_select || !held.values.length);
  const save = (answer: PartDraft) =>
    onDraft({
      open: open.id,
      answers: { ...draft?.answers, [open.id]: answer },
    });
  const goTo = (id: string) => {
    moved.current = true;
    onDraft({ answers: { ...draft?.answers }, open: id });
  };
  const goOn = (answer = held) => {
    if (sending || !partValues(open, answer).length) return;
    if (next) {
      moved.current = true;
      onDraft({
        open: next.id,
        answers: { ...draft?.answers, [open.id]: answer },
      });
    } else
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
  const pick = (id: string): PartDraft | undefined => {
    if (sending) return;
    const answer = open.multi_select
      ? {
          ...held,
          values: held.values.includes(id)
            ? held.values.filter((value) => value !== id)
            : // In the order offered, so the line reads like the list.
              open.options
                .map((option) => option.id)
                .filter((value) => value === id || held.values.includes(value)),
        }
      : { ...held, values: [id] };
    save(answer);
    return answer;
  };

  const onKeyDown = (event: KeyboardEvent<HTMLLIElement>) => {
    if (
      event.altKey ||
      event.metaKey ||
      event.ctrlKey ||
      event.shiftKey ||
      event.nativeEvent.isComposing
    )
      return;
    const target = event.target as HTMLElement;
    const writing = target instanceof HTMLTextAreaElement;
    if (!target.hasAttribute("data-choice")) return;
    const list = [
      ...event.currentTarget.querySelectorAll<HTMLElement>("[data-choice]"),
    ];
    const at = list.indexOf(target);
    if (event.key === "Enter") {
      event.preventDefault();
      if (event.repeat) return;
      const option = open.options[at];
      // Enter takes the choice it is on; on one already taken, it goes on.
      if (option && !held.values.includes(option.id)) {
        const answer = pick(option.id);
        if (answer && !open.multi_select) goOn(answer);
      } else goOn();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const down = event.key === "ArrowDown";
      // Inside written text the arrows move the caret until it reaches an end.
      if (writing && target.selectionStart !== (down ? target.value.length : 0))
        return;
      event.preventDefault();
      const to = at + (down ? 1 : -1);
      if (to >= list.length) onLeave();
      else list[Math.max(0, to)]?.focus();
    } else if (!writing && /^[1-9]$/.test(event.key)) {
      const index = Number(event.key) - 1;
      const option = open.options[index];
      if (!option && index !== open.options.length) return;
      event.preventDefault();
      list[index]?.focus();
      if (option) pick(option.id);
    }
  };

  return (
    <>
      <ol className="chat-question-parts">
        {parts.map((part, index) => {
          const values = partValues(part, partDraft(draft, part.id));
          const labels = values.map(
            (value) =>
              part.options.find((option) => option.id === value)?.label ??
              value,
          );
          if (part !== open)
            return values.length ? (
              <li key={part.id} data-part="answered">
                <span className="chat-part-mark">
                  <Check size={16} aria-hidden />
                </span>
                <span className="chat-part-ask">{part.prompt}</span>
                <span className="chat-part-answer">{labels.join(", ")}</span>
                <Button
                  type="button"
                  variant="ghost"
                  size="compact"
                  disabled={sending}
                  aria-label={`Change the answer to question ${index + 1}`}
                  onClick={() => goTo(part.id)}
                >
                  Change
                </Button>
              </li>
            ) : (
              <li key={part.id} data-part="next">
                <span className="chat-part-mark">{index + 1}</span>
                <span className="chat-part-ask">{part.prompt}</span>
              </li>
            );
          const kind = part.multi_select ? "many" : "one";
          const other = (
            <textarea
              data-choice={part.options.length}
              rows={2}
              value={held.other}
              readOnly={sending}
              aria-label={part.options.length ? "Something else" : part.prompt}
              onChange={(event) =>
                save({
                  other: event.target.value,
                  // Writing takes the place of the one choice.
                  values: part.multi_select ? held.values : [],
                })
              }
            />
          );
          return (
            <li
              key={part.id}
              ref={openRow}
              data-part="open"
              onKeyDown={onKeyDown}
            >
              <span className="chat-part-mark">{index + 1}</span>
              <div
                role="group"
                aria-label={
                  parts.length > 1
                    ? `Question ${index + 1} of ${parts.length}: ${part.prompt}`
                    : part.prompt
                }
              >
                <h4>{part.prompt}</h4>
                {part.multi_select && part.options.length > 0 && (
                  <p className="chat-request-reason">Choose any that apply.</p>
                )}
                <div className="chat-request-options">
                  {part.options.map((option, at) => (
                    <button
                      key={option.id}
                      type="button"
                      className="chat-option"
                      data-choice={at}
                      data-pick={kind}
                      aria-pressed={held.values.includes(option.id)}
                      aria-disabled={sending || undefined}
                      aria-keyshortcuts={at < 9 ? String(at + 1) : undefined}
                      onClick={() => pick(option.id)}
                    >
                      <span>{option.label}</span>
                      {at < 9 && <ButtonKeyHint>{at + 1}</ButtonKeyHint>}
                      {option.description && (
                        <small>{option.description}</small>
                      )}
                    </button>
                  ))}
                  {part.options.length > 0 ? (
                    <label
                      className="chat-option"
                      data-pick={kind}
                      data-checked={written ? "" : undefined}
                    >
                      <span>Something else</span>
                      {part.options.length < 9 && (
                        <ButtonKeyHint>{part.options.length + 1}</ButtonKeyHint>
                      )}
                      {other}
                    </label>
                  ) : (
                    other
                  )}
                </div>
              </div>
            </li>
          );
        })}
      </ol>
      <div className="chat-request-footer">
        <span className="chat-request-reason">
          {`${open.multi_select && chosen ? `${chosen} chosen. ` : ""}Your answers are kept if you leave this Chat.`}
        </span>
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
