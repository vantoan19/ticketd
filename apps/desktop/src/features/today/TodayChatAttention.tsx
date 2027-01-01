import { use, useState, type KeyboardEvent } from "react";
import { ContextMenuItem } from "@/components/ui/context-menu";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  ChatError,
  useChatClient,
  type ChatSummary,
  type RequestAnswer,
  type ItemOf,
} from "@/features/chats/client";
import type { PartDraft, PartsDraft } from "@/features/chats/question-drafts";
import { partDraft, partValues } from "@/features/chats/question-parts";
import { useChat } from "@/features/chats/use-chats";
import { agentPageId } from "@/features/settings/settings-sections";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { TodayMessage } from "./TodayMessage";
import type { TodayOperation } from "./TodayAttention";

type Answer = ItemOf<"request">;

export function TodayChatAttention({
  menu,
  chat,
  complete,
  disabled,
  shortcutsAfter,
  openChat,
  giveToAnother,
  perform,
}: {
  menu?: boolean;
  chat: ChatSummary;
  complete?: (() => void) | undefined;
  disabled: boolean;
  shortcutsAfter: number;
  openChat: () => void;
  giveToAnother: () => void;
  perform: (operation: TodayOperation) => void;
}) {
  const { snapshot, error, retry } = useChat(chat.id);
  const chats = useChatClient();
  const settings = use(SettingsNavigation);
  const items = snapshot?.items ?? [];
  const requests = items.filter(
    (item): item is Answer =>
      item.kind === "request" && item.state === "pending",
  );
  const first = requests[0];
  const [answered, setAnswered] = useState(0);
  const problem = snapshot?.chat.problem;
  const turn = chat.status.attention_turn;
  const recentMessage = items.filter((item) => item.kind === "user").at(-1);
  const currentTurn = items.filter((item) => item.kind === "turn").at(-1);
  const open = (
    <Button type="button" size="sm" variant="ghost" onClick={openChat}>
      {first?.connector_approval ? "Review in Chat" : "Open Chat"}
    </Button>
  );

  if (menu && (!snapshot || first || chat.today_answer)) return null;
  if (!snapshot)
    return error ? (
      <FailureAlert failure={error} onRetry={retry} />
    ) : (
      <p className="text-sm text-muted-foreground">Reading Chat…</p>
    );

  if (first)
    return (
      <>
        {requests.length + answered > 1 && (
          <p className="text-xs text-muted-foreground">
            {answered + 1} of {requests.length + answered}
          </p>
        )}
        {first.connector_approval ? (
          <p className="my-1.5 text-sm wrap-anywhere">{first.title}</p>
        ) : (
          <TodayRequest
            request={first}
            key={first.id}
            disabled={disabled}
            shortcutsAfter={shortcutsAfter}
            onAnswer={(answer, label) =>
              perform({
                message: label
                  ? `${chat.title} goes on with “${label}”`
                  : `${chat.title} goes on`,
                delayed: true,
                send: async () => {
                  await chats.answer(chat.id, first.id, answer);
                  setAnswered((count) => count + 1);
                },
              })
            }
          />
        )}
        {open}
      </>
    );

  // The sent message waits in the Chat, and its buttons are there. Anything sent
  // from here would queue behind it.
  if (chat.handoff_waits)
    return menu ? null : <div className="mt-2">{open}</div>;

  const recovery = problem?.kind ?? chat.problem;
  const setupProblem =
    recovery === "not_installed" ||
    recovery === "not_signed_in" ||
    recovery === "incompatible";
  const needsSettings = setupProblem && !problem?.past;
  const canContinue =
    chat.status.can_continue ||
    recovery === "usage_limit" ||
    (setupProblem && !needsSettings);
  function sendForTurn(text: string) {
    return async () => {
      const abort = new AbortController();
      try {
        const fresh = await chats.openChat(chat.id, abort.signal);
        const latest = fresh.items
          .filter((item) => item.kind === "turn")
          .at(-1);
        if (
          fresh.chat.retention !== "active" ||
          latest?.id !== currentTurn?.id ||
          latest?.outcome !== currentTurn?.outcome
        )
          throw new Error(
            "The Chat moved on. Open the Chat to see its latest turn.",
          );
        await chats.send(chat.id, text);
      } finally {
        abort.abort();
      }
    };
  }
  async function retryMessage(message: ItemOf<"user">) {
    const ids = message.attachments?.map(({ id }) => id) ?? [];
    const images = message.images ?? [];
    // An older Chat view may have preview images without attachment IDs.
    if (
      (images.length && images.some(({ id }) => !ids.includes(id))) ||
      (ids.length && (!currentTurn || !chats.retryMessage))
    ) {
      throw new ChatError(
        "gone",
        "An original attachment is unavailable. Open Chat and attach the file before sending again.",
      );
    }
    if (currentTurn && chats.retryMessage)
      await chats.retryMessage(chat.id, currentTurn.id, message.id, ids);
    else await sendForTurn(message.text)();
  }
  function tryAgain(message: ItemOf<"user">) {
    perform({
      message: `${chat.title} goes on`,
      delayed: true,
      failureAction: "retry the message",
      send: () => retryMessage(message),
    });
  }
  const canGive = recovery === "usage_limit" || chat.status.rank === "failed";
  if (menu)
    return (
      <>
        {!canContinue && chat.status.rank === "failed" && recentMessage && (
          <ContextMenuItem
            disabled={disabled}
            onSelect={() => tryAgain(recentMessage)}
          >
            Try again
          </ContextMenuItem>
        )}
        {canGive && (
          <ContextMenuItem disabled={disabled} onSelect={giveToAnother}>
            Give to another agent
          </ContextMenuItem>
        )}
      </>
    );
  if (chat.today_answer) {
    const reply = items.filter((item) => item.kind === "response").at(-1);
    return (
      <>
        {reply?.text && (
          <p className="wrap-anywhere whitespace-pre-wrap text-sm">
            {reply.text}
          </p>
        )}
        <TodayMessage
          label={
            "Write back to " + (chat.started_agent_name ?? chat.harness_name)
          }
          disabled={disabled}
          send={(words) => sendForTurn(words)()}
          perform={perform}
        />
        <div className="flex flex-wrap items-center gap-2">
          {complete && (
            <Button size="sm" disabled={disabled} onClick={complete}>
              Tick to-do
            </Button>
          )}
          {open}
        </div>
      </>
    );
  }
  return (
    <>
      {(problem?.message || problem?.title) && (
        <p className="text-sm">{problem.message ?? problem.title}</p>
      )}
      <div className="mt-2 flex flex-wrap items-center gap-2">
        {needsSettings && chat.harness_id && settings && (
          <Button
            size="sm"
            onClick={() => settings(agentPageId(chat.harness_id!))}
          >
            Open Settings
          </Button>
        )}
        {!needsSettings && canContinue && (
          <Button
            size="sm"
            disabled={disabled}
            onClick={() =>
              perform({
                message: `${chat.title} goes on`,
                send:
                  turn && chats.continueInterrupted && chat.status.can_continue
                    ? () => chats.continueInterrupted!(chat.id, turn)
                    : sendForTurn("Continue from where you left off."),
              })
            }
          >
            Continue
          </Button>
        )}
        {recovery === "usage_limit" && !problem?.resets_at && (
          <Button
            size="sm"
            variant="outline"
            disabled={disabled}
            onClick={() =>
              perform({
                message: "Checked again",
                send: () => chats.checkAgain(chat.id),
              })
            }
          >
            Check again
          </Button>
        )}
        {!canContinue && chat.status.rank === "failed" && recentMessage && (
          <Button
            size="sm"
            disabled={disabled}
            onClick={() => tryAgain(recentMessage)}
          >
            Try again
          </Button>
        )}
        {recovery === "uncertain_delivery" &&
          problem?.message_id &&
          (["resend", "discard"] as const).map((decision) => (
            <Button
              size="sm"
              key={decision}
              disabled={disabled}
              variant={decision === "resend" ? "default" : "outline"}
              onClick={() =>
                perform({
                  message:
                    decision === "resend" ? "Sending it again" : "Set aside",
                  delayed: decision === "resend",
                  send: () =>
                    chats.resolveUncertain(
                      chat.id,
                      problem.message_id!,
                      decision,
                    ),
                  ...(decision === "discard" && {
                    undo: () =>
                      chats.resolveUncertain(
                        chat.id,
                        problem.message_id!,
                        "undo_discard",
                      ),
                  }),
                })
              }
            >
              {decision === "resend" ? "Send it again" : "Don’t send"}
            </Button>
          ))}
        {canGive && (
          <Button
            size="sm"
            variant="outline"
            disabled={disabled}
            onClick={giveToAnother}
          >
            Give to another agent
          </Button>
        )}
        {open}
      </div>
    </>
  );
}

function TodayRequest({
  request,
  disabled,
  shortcutsAfter,
  onAnswer,
}: {
  request: Answer;
  disabled: boolean;
  shortcutsAfter: number;
  onAnswer: (answer: RequestAnswer, label?: string) => void;
}) {
  const [text, setText] = useState("");
  const [draft, setDraft] = useState<PartsDraft>();
  const question = request.request === "question";
  const parts = question ? request.parts : null;
  function savePart(id: string, draft: PartDraft) {
    setDraft((previous) => ({
      answers: { ...previous?.answers, [id]: draft },
    }));
  }
  function handleNumbers(event: KeyboardEvent<HTMLElement>) {
    if (
      disabled ||
      Date.now() < shortcutsAfter ||
      event.repeat ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey ||
      !/^[1-9]$/.test(event.key) ||
      (event.target instanceof Element &&
        event.target.closest(
          "input:not([data-today-choice]), textarea, select, [contenteditable]",
        ))
    )
      return;
    const scope =
      (event.target as HTMLElement).closest("fieldset") ?? event.currentTarget;
    const option = scope.querySelector<HTMLElement>(
      `[data-today-choice="${event.key}"]`,
    );
    if (option) {
      event.preventDefault();
      event.stopPropagation();
      option.click();
    }
  }
  const answers =
    parts?.map((part) => ({
      question_id: part.id,
      values: partValues(part, partDraft(draft, part.id)),
    })) ?? [];
  return (
    <form
      className="rounded-lg border border-border"
      aria-label={request.title}
      onKeyDown={handleNumbers}
      onSubmit={(event) => {
        event.preventDefault();
        if (disabled) return;
        if (answers.length && answers.every(({ values }) => values.length))
          onAnswer({ answers });
        else if (text.trim()) onAnswer({ text: text.trim() }, text.trim());
      }}
    >
      <div className="p-3">
        <h3 className="text-sm font-medium">{request.title}</h3>
        {!question && (
          <>
            {(request.command || request.subject) && (
              <pre className="mt-2 whitespace-pre-wrap wrap-anywhere rounded-md bg-muted p-2 text-xs">
                {request.command || request.subject}
              </pre>
            )}
            {request.reason && <p className="mt-2 text-sm">{request.reason}</p>}
          </>
        )}
      </div>
      {parts?.length ? (
        <>
          {parts.map((part) => {
            const held = partDraft(draft, part.id);
            return (
              <fieldset
                key={part.id}
                className="mx-3 mb-3 min-w-0"
                disabled={disabled}
              >
                <legend className="mb-1 text-sm">{part.prompt}</legend>
                <div className="overflow-hidden rounded-lg border border-border">
                  {part.options.map((option, at) => {
                    const selected = held.values.includes(option.id);
                    return (
                      <label
                        key={option.id}
                        className="flex min-h-11 items-start gap-3 border-b border-border px-3 py-2 text-sm hover:bg-muted"
                      >
                        <input
                          type={part.multi_select ? "checkbox" : "radio"}
                          className="mt-0.5 size-4 shrink-0 accent-primary"
                          name={`${request.id}-${part.id}`}
                          checked={selected}
                          data-today-choice={at + 1}
                          onChange={() => {
                            if (!part.multi_select && parts.length === 1) {
                              onAnswer(
                                {
                                  answers: [
                                    {
                                      question_id: part.id,
                                      values: [option.id],
                                    },
                                  ],
                                },
                                option.label,
                              );
                              return;
                            }
                            const values = part.multi_select
                              ? part.options
                                  .map(({ id }) => id)
                                  .filter((id) =>
                                    id === option.id
                                      ? !selected
                                      : held.values.includes(id),
                                  )
                              : [option.id];
                            savePart(part.id, {
                              other: part.multi_select ? held.other : "",
                              values,
                            });
                          }}
                        />
                        <span className="min-w-0 flex-1">
                          {option.label}
                          {option.description && (
                            <span className="block text-xs text-muted-foreground">
                              {option.description}
                            </span>
                          )}
                        </span>
                        {at < 9 && <ButtonKeyHint>{at + 1}</ButtonKeyHint>}
                      </label>
                    );
                  })}
                  <textarea
                    className="block w-full bg-transparent px-3 py-2 text-sm"
                    rows={2}
                    aria-label={
                      part.options.length
                        ? `Your own answer to ${part.prompt}`
                        : part.prompt
                    }
                    placeholder="Write your own answer…"
                    value={held.other}
                    onChange={(event) =>
                      savePart(part.id, {
                        values: part.multi_select ? held.values : [],
                        other: event.target.value,
                      })
                    }
                  />
                </div>
              </fieldset>
            );
          })}
          <Button
            type="submit"
            size="sm"
            className="m-3 mt-0"
            disabled={disabled || answers.some(({ values }) => !values.length)}
          >
            {parts.length === 1 ? "Send answer" : "Send answers"}
          </Button>
        </>
      ) : (
        <>
          {request.options.map((option, at) => (
            <button
              type="button"
              key={option.id}
              className="flex w-full items-center justify-between gap-3 border-t border-border px-3 py-2 text-left text-sm hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
              data-today-choice={at + 1}
              disabled={disabled}
              onClick={() => onAnswer({ option_id: option.id }, option.label)}
            >
              <span>
                {option.label}
                {option.description && (
                  <span className="block text-xs text-muted-foreground">
                    {option.description}
                  </span>
                )}
                {option.warning && (
                  <span className="block text-xs text-muted-foreground">
                    {option.warning}
                  </span>
                )}
              </span>
              {at < 9 && <ButtonKeyHint>{at + 1}</ButtonKeyHint>}
            </button>
          ))}
          {question && (request.free_text || !request.options.length) && (
            <div className="flex flex-wrap items-end gap-2 border-t border-border p-3">
              <textarea
                rows={2}
                aria-label="Write your own answer"
                placeholder="Write your own answer…"
                className="min-w-40 flex-1 rounded-md border border-border bg-transparent p-2 text-sm"
                value={text}
                disabled={disabled}
                onChange={(event) => setText(event.target.value)}
              />
              <Button
                type="submit"
                size="sm"
                disabled={disabled || !text.trim()}
              >
                Send answer
              </Button>
            </div>
          )}
        </>
      )}
    </form>
  );
}
