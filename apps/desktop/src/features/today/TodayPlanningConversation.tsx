import { useEffect, useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Input } from "@/components/ui/input";
import {
  useStatusLine,
  useStatusLineAbove,
} from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  planningClient,
  type PlanningMessage,
  type PlanningPlace,
  type PlanningView,
} from "@/lib/api/today";
import { useWrote } from "@/lib/workspace-reads";
import type { PlanningChoice } from "./TodayPlanning";
import { useTodaySend } from "./use-today-send";

type Draft = {
  key: number;
  text: string;
  input: PlanningMessage;
  helper: PlanningChoice;
  place: PlanningPlace;
};

type Active = { draft: Draft; claim?: string };

const starters = ["I only have two hours", "What can wait?"];

export function TodayPlanningConversation({
  data,
  helper,
  replacement,
  place,
  picker,
  speaker,
  responder = helper,
  onOpenChat,
  refresh,
}: {
  data: PlanningView;
  helper: PlanningChoice;
  replacement: PlanningChoice | undefined;
  place: PlanningPlace;
  picker: ReactNode;
  speaker: ReactNode;
  responder?: PlanningChoice;
  onOpenChat: (() => void) | undefined;
  refresh: () => Promise<void>;
}) {
  const [text, setText] = useState("");
  const [focused, setFocused] = useState(false);
  const [queued, setQueued] = useState<Draft[]>([]);
  const [active, setActive] = useState<Active>();
  const [failure, setFailure] = useState<{ draft: Draft; reason: string }>();
  const [dismissed, setDismissed] = useState<string>();
  const [reverting, setReverting] = useState(false);
  const nextKey = useRef(0);
  const dispatching = useRef(false);
  const field = useRef<HTMLInputElement>(null);
  const send = useTodaySend();
  const line = useStatusLine();
  const [tray, setTray] = useState<HTMLElement | null>(null);
  useStatusLineAbove(tray);
  const wrote = useWrote();
  const turn = data.turn;
  const conversation = data.conversation;
  const working = turn?.state === "working";
  const reply = turn?.state === "finished" ? conversation?.reply : null;
  const question =
    turn?.state === "finished" ? turn.question?.split("\n", 1)[0] : null;
  const changes = conversation?.changes ?? [];
  const actions = conversation?.actions ?? [];
  const saved = [...changes, ...actions];

  useEffect(() => {
    const timer = window.setTimeout(() => {
      if (active?.claim && turn?.id === active.claim && !working) {
        setActive(undefined);
        if (turn?.state !== "finished" && turn?.state !== "dismissed") {
          setText((draft) => draft || active.draft.text);
          const reason =
            turn?.state === "limit"
              ? active.draft.helper.name + " reached your usage limit."
              : active.draft.helper.name + " could not finish the message.";
          const reset = data.resets_at
            ? " It resets " +
              new Intl.DateTimeFormat(undefined, {
                weekday: "long",
                hour: "numeric",
                minute: "2-digit",
              }).format(new Date(data.resets_at * 1000)) +
              "."
            : "";
          setFailure({ draft: active.draft, reason: reason + reset });
        }
        if (conversation?.changes.length || conversation?.actions.length)
          void wrote();
        return;
      }
      const next = queued[0];
      if (
        !next ||
        active ||
        working ||
        failure ||
        dispatching.current ||
        send.pending
      )
        return;
      dispatching.current = true;
      const pop = () =>
        setQueued((items) => items.filter((item) => item.key !== next.key));
      const restore = () => setText((draft) => draft || next.text);
      const failed = (reason: unknown) => {
        pop();
        restore();
        dispatching.current = false;
        setActive(undefined);
        setFailure({
          draft: next,
          reason: describeFailure(reason, "send your message").sentence,
        });
      };
      const scheduled = send.schedule({
        message: "Message to " + next.helper.name,
        onCancel() {
          pop();
          restore();
          dispatching.current = false;
        },
        onError: failed,
        async send() {
          pop();
          setActive({ draft: next });
          const claim = await planningClient.message(
            next.helper.to,
            next.input,
            next.place,
          );
          setActive({ draft: next, claim });
          setDismissed(undefined);
          dispatching.current = false;
          await refresh();
        },
      });
      if (!scheduled) dispatching.current = false;
    }, 0);
    return () => window.clearTimeout(timer);
  }, [
    active,
    conversation,
    data.resets_at,
    failure,
    queued,
    refresh,
    send,
    turn,
    working,
    wrote,
  ]);

  function queue(
    words: string,
    recipient = helper,
    input?: PlanningMessage,
    first = false,
  ) {
    const message = words.trim();
    if (!message || recipient.unavailable) return;
    const draft = {
      key: ++nextKey.current,
      text: message,
      input: input ?? { kind: "text" as const, message },
      helper: recipient,
      place,
    };
    setQueued((items) => (first ? [draft, ...items] : [...items, draft]));
    setText("");
    setFailure(undefined);
    field.current?.focus();
  }

  function choose(label: string, option: number | null) {
    if (turn)
      queue(label, responder, { kind: "choice", claim: turn.id, option });
  }

  async function undo() {
    if (!turn) return;
    setReverting(true);
    try {
      const result = await planningClient.undo(turn.chat_id, turn.id);
      await wrote();
      await refresh();
      line.show({
        message: result.skipped
          ? "Restored " +
            result.restored +
            " changes. Left " +
            result.skipped +
            " newer edits in place."
          : "Undid the planning changes",
      });
    } catch (reason) {
      line.show({
        message: describeFailure(reason, "undo planning changes").sentence,
      });
    } finally {
      setReverting(false);
    }
  }

  const displayed = active?.draft.text ?? turn?.message;
  const title = helper.unavailable
    ? helper.name + " · " + helper.unavailable
    : "Ask " +
      helper.name +
      (place === "past"
        ? " about these days"
        : place === "upcoming"
          ? " to plan ahead"
          : " to plan or change your day") +
      "…";
  const visible = !turn || dismissed !== turn.id;
  const showReply =
    visible &&
    Boolean(displayed || question || reply || changes.length || actions.length);
  const next =
    !working && !active && !question && changes.length === 0
      ? conversation?.next_step
      : null;
  return (
    <section
      ref={setTray}
      aria-label="Planning conversation"
      className="min-w-0 rounded-xl border"
    >
      {(showReply || failure || queued.length > 0) && (
        <div className="max-h-[35vh] space-y-2 overflow-auto border-b px-3 py-2.5">
          {failure ? (
            <div className="flex flex-wrap items-start gap-2">
              <p role="alert" className="min-w-0 flex-1 wrap-anywhere text-sm">
                {failure.reason}
              </p>
              {!helper.unavailable && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() =>
                    queue(text || failure.draft.text, helper, undefined, true)
                  }
                >
                  Try again
                </Button>
              )}
              {replacement && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() =>
                    queue(
                      text || failure.draft.text,
                      replacement,
                      undefined,
                      true,
                    )
                  }
                >
                  Ask {replacement.name}
                </Button>
              )}
              {onOpenChat && (
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  title="Open Chat"
                  aria-label="Open Chat"
                  onClick={onOpenChat}
                >
                  <DesktopIcon name="ArrowUpRight" size={14} />
                </Button>
              )}
              <Button
                type="button"
                variant="ghost"
                size="icon"
                aria-label="Close send failure"
                onClick={() => {
                  setFailure(undefined);
                  setDismissed(turn?.id);
                  field.current?.focus();
                }}
              >
                <DesktopIcon name="X" size={14} />
              </Button>
            </div>
          ) : (
            showReply && (
              <div className="flex flex-col gap-1.5">
                {displayed && (
                  <p className="ms-8 line-clamp-4 wrap-anywhere text-xs text-muted-foreground">
                    {displayed}
                  </p>
                )}
                <div className="flex flex-wrap items-start gap-2">
                  <span className="shrink-0" aria-hidden="true">
                    {speaker}
                  </span>
                  <div
                    aria-live="polite"
                    className="min-w-0 flex-1 basis-44 wrap-anywhere text-sm"
                  >
                    {working || active ? (
                      <span className="text-muted-foreground">
                        Reading your message…
                      </span>
                    ) : (
                      <div className="line-clamp-4 whitespace-pre-wrap">
                        {saved.length ? saved.join(". ") + "." : null}
                        {question
                          ? (saved.length ? "\n" : "") + question
                          : null}
                        {!question &&
                          !saved.length &&
                          (reply ?? "Nothing was added to the day.")}
                      </div>
                    )}
                  </div>
                  {!working && !active && (
                    <div className="flex max-w-full flex-wrap items-center gap-1">
                      {question &&
                        conversation?.options.map((option, index) => (
                          <Button
                            variant="outline"
                            size="sm"
                            key={index}
                            type="button"
                            onClick={() => choose(option, index)}
                          >
                            <span className="min-w-0 truncate">{option}</span>
                          </Button>
                        ))}
                      {next && (
                        <Button
                          variant="outline"
                          size="sm"
                          type="button"
                          onClick={() => choose(next, null)}
                        >
                          <span className="min-w-0 truncate">{next}</span>
                        </Button>
                      )}
                      {conversation?.can_undo && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          disabled={reverting}
                          onClick={() => void undo()}
                        >
                          Undo
                        </Button>
                      )}
                      {onOpenChat && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon"
                          title="Open Chat"
                          aria-label="Open Chat"
                          onClick={onOpenChat}
                        >
                          <DesktopIcon name="ArrowUpRight" size={14} />
                        </Button>
                      )}
                      {turn && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon"
                          aria-label="Close planning reply"
                          onClick={() => {
                            setDismissed(turn.id);
                            field.current?.focus();
                          }}
                        >
                          <DesktopIcon name="X" size={14} />
                        </Button>
                      )}
                    </div>
                  )}
                </div>
              </div>
            )
          )}
          {queued.length > 0 && (
            <ul aria-label="Messages to send" className="ms-8 space-y-1">
              {queued.map((draft) => (
                <li className="flex items-center gap-2" key={draft.key}>
                  <span className="min-w-0 flex-1 wrap-anywhere text-xs text-muted-foreground">
                    Next: {draft.text}
                  </span>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    aria-label={"Take back " + draft.text}
                    onClick={() => {
                      if (send.pending && queued[0]?.key === draft.key) {
                        line.dismiss();
                      } else {
                        setQueued((items) =>
                          items.filter((item) => item.key !== draft.key),
                        );
                        setText((current) => current || draft.text);
                      }
                      field.current?.focus();
                    }}
                  >
                    <DesktopIcon name="X" size={14} />
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      <form
        aria-label="Ask your planning helper"
        className="today-planning-form flex flex-wrap items-center gap-1 p-2 text-sm"
        onSubmit={(event) => {
          event.preventDefault();
          queue(text, helper, undefined, Boolean(failure));
        }}
        onFocus={() => setFocused(true)}
        onBlur={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget))
            setFocused(false);
        }}
      >
        {picker}
        <Input
          ref={field}
          variant="inline"
          className="h-8 min-w-0 flex-1 basis-36"
          aria-label={"Message to " + helper.name}
          placeholder={title}
          maxLength={4000}
          value={text}
          onChange={(event) => setText(event.currentTarget.value)}
        />
        {focused &&
          !text &&
          !helper.unavailable &&
          place === "today" &&
          starters.map((starter) => (
            <Button
              type="button"
              variant="outline"
              size="sm"
              key={starter}
              onClick={() => queue(starter)}
            >
              {starter}
            </Button>
          ))}
        <Button
          type="submit"
          variant="outline"
          size="icon-sm"
          aria-label="Send planning message"
          disabled={!text.trim() || Boolean(helper.unavailable)}
        >
          <DesktopIcon name="ArrowUp" size={14} />
        </Button>
      </form>
    </section>
  );
}
