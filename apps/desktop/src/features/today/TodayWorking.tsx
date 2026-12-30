import { ContextMenuItem } from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { use, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusDot } from "@/components/ui/status-dot";
import { useStatusLine } from "@/components/ui/use-status-line";
import { automationsClient } from "@/features/automations/client";
import { RunNavigation } from "@/features/automations/navigation";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useChatClient } from "@/features/chats/client";
import { useChatRequests } from "@/features/chats/use-chats";
import { describeFailure } from "@/lib/api/describe-failure";
import { formatTime } from "@/lib/format";
import { useWrote } from "@/lib/workspace-reads";
import { TodayMessage } from "./TodayMessage";
import { TodayTicketCopy } from "./TodayTicketCopy";
import { useTodaySend } from "./use-today-send";
import type { TodayOperation } from "./TodayAttention";
import type { TodayWorkRow } from "./today-working-model";

export function TodayWorking({
  rows,
  focusWork,
  now,
  disabled,
  onOpenTicket,
}: {
  rows: TodayWorkRow[];
  focusWork?: { reference: string } | undefined;
  now: number;
  disabled: boolean;
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  const [hidden, setHidden] = useState<Set<string> | null>(null);
  if (hidden === null && rows.length) {
    setHidden(
      new Set(rows.length > 7 ? rows.slice(5).map(({ key }) => key) : []),
    );
  }
  if (hidden?.size && rows.length <= 7) setHidden(new Set());

  const [expanded, setExpanded] = useState<string>();
  const [focusOrder, setFocusOrder] = useState<string[]>();
  const [pending, setPending] = useState<string>();
  const chats = useChatClient();
  const sending = useTodaySend();
  const [stopUnconfirmed, setStopUnconfirmed] = useState<string>();
  const locked = useRef(false);
  const { requestChat } = useChatRequests();
  const openRun = use(RunNavigation);
  const status = useStatusLine();
  const wrote = useWrote();
  const list = useRef<HTMLUListElement>(null);
  const handled = useRef<typeof focusWork>(undefined);
  const requested =
    focusWork && rows.find(({ tickets }) => tickets.has(focusWork.reference));
  const requestedKey = requested?.key;
  const requestedAgent = requested?.agent;
  useEffect(() => {
    if (!focusWork || !requestedKey || handled.current === focusWork) return;
    handled.current = focusWork;
    setHidden(new Set());
    const frame = requestAnimationFrame(() => {
      const row = [
        ...(list.current?.querySelectorAll<HTMLElement>("[data-work-key]") ??
          []),
      ].find((candidate) => candidate.dataset.workKey === requestedKey);
      row?.scrollIntoView?.({ block: "nearest" });
      (row?.querySelector("button") ?? row)?.focus({ preventScroll: true });
      status.show({ message: requestedAgent + " is on it already" });
    });
    return () => cancelAnimationFrame(frame);
  }, [focusWork, requestedKey, requestedAgent, status]);
  const ordered = focusOrder
    ? [
        ...focusOrder.flatMap((key) => rows.filter((row) => row.key === key)),
        ...rows.filter(({ key }) => !focusOrder.includes(key)),
      ]
    : rows;
  const visible = ordered.filter(({ key }) => !hidden?.has(key));
  if (!rows.length) return null;

  async function perform(
    row: TodayWorkRow,
    action: () => Promise<unknown>,
    message: string,
    stopping = false,
  ) {
    if (locked.current) return;
    locked.current = true;
    setPending(row.key);
    const timer = stopping
      ? window.setTimeout(() => setStopUnconfirmed(row.key), 10_000)
      : undefined;
    try {
      await action();
      await wrote();
      status.show({ message });
    } catch (reason) {
      const failure = describeFailure(reason, "update the work");
      status.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        action: {
          label: "Retry",
          run: () => perform(row, action, message, stopping),
        },
      });
    } finally {
      window.clearTimeout(timer);
      setStopUnconfirmed(undefined);
      setPending(undefined);
      locked.current = false;
    }
  }

  return (
    <section className="mt-8" aria-label="Agents at work">
      <h3 className="mb-2 text-(length:--text-reading) leading-(--text-reading-line) font-medium">
        Working now{" "}
        <span className="ms-1 text-ui leading-(--text-ui-line) font-normal text-muted-foreground tabular-nums">
          {rows.length}
        </span>
      </h3>
      <ul
        aria-label="Working now"
        ref={list}
        onFocus={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget))
            setFocusOrder(ordered.map(({ key }) => key));
        }}
        onBlur={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget))
            setFocusOrder(undefined);
        }}
      >
        {visible.map((row) => {
          const { key, title, agent, tickets } = row;
          const chat = row.kind === "chat" ? row.chat : undefined;
          const reference = tickets.values().next().value;
          const open = expanded === key;
          const reset =
            chat?.limit_resets_at != null && chat.limit_resets_at * 1_000 > now
              ? new Date(chat.limit_resets_at * 1_000)
              : null;
          const unconfirmed =
            stopUnconfirmed === key || chat?.problem === "stop_unconfirmed";
          const detail = unconfirmed
            ? "Hasn’t confirmed that it stopped"
            : workingDetail(row, now, reset);
          const busy = disabled || Boolean(pending);
          const canStop = (chat || row.kind === "run") && !unconfirmed;
          const canSchedule = chat && reset && !chat.continue_at;
          const stopping = chat?.status.word === "Stopping";
          const stop = () =>
            void perform(
              row,
              () =>
                row.kind === "run"
                  ? automationsClient.stopRun(row.run.id)
                  : chats.stop(chat!.id),
              row.kind === "run"
                ? "The run stopped"
                : agent +
                    (row.todo ? " stopped. It’s on your to-dos" : " stopped"),
              true,
            );
          const scheduleContinue = () => {
            if (chat && reset)
              void perform(
                row,
                () => chats.scheduleContinue(chat.id, reset.toISOString()),
                agent + " will continue at " + formatTime(reset),
              );
          };
          function message(operation: TodayOperation) {
            if (sending.pending || locked.current) return;
            if (!operation.delayed) {
              void perform(
                row,
                operation.send,
                operation.message ?? "Message sent",
              );
              return;
            }
            sending.schedule({
              message: operation.message ?? "Sending message",
              send: async () => {
                await operation.send();
              },
              onError: (reason) => {
                const failure = describeFailure(reason, "send the message");
                status.show({
                  tone: "error",
                  message: failure.title + ". " + failure.sentence,
                  details: failure.details,
                  action: { label: "Retry", run: () => message(operation) },
                });
              },
            });
          }
          const openChat = () => {
            if (chat)
              requestChat({
                kind: "open",
                chatId: chat.id,
                retention: chat.retention,
              });
          };
          const line = (
            <>
              <span className="block wrap-anywhere">{title}</span>
              <span className="mt-0.5 block wrap-anywhere text-ui leading-(--text-ui-line) font-normal text-muted-foreground">
                {[
                  agent,
                  tickets.size > 1 && tickets.size + " tickets",
                  detail,
                  row.reminder &&
                    "Reminds you at " + formatTime(new Date(row.reminder)),
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </span>
            </>
          );
          return (
            <ContextMenuTarget
              key={key}
              label={title + " actions"}
              menu={() => (
                <>
                  {reference && onOpenTicket && (
                    <ContextMenuItem onSelect={() => onOpenTicket(reference)}>
                      Open ticket
                    </ContextMenuItem>
                  )}
                  {chat && (
                    <ContextMenuItem onSelect={openChat}>
                      Open Chat
                    </ContextMenuItem>
                  )}
                  {row.kind === "run" && openRun && (
                    <ContextMenuItem onSelect={() => openRun(row.run.id)}>
                      Open run
                    </ContextMenuItem>
                  )}
                  {chat && !unconfirmed && (
                    <ContextMenuItem
                      disabled={busy || sending.pending || stopping}
                      onSelect={() => setExpanded(key)}
                    >
                      Message {agent}
                    </ContextMenuItem>
                  )}
                  {canSchedule && (
                    <ContextMenuItem
                      disabled={busy}
                      onSelect={scheduleContinue}
                    >
                      Continue at {formatTime(reset)}
                    </ContextMenuItem>
                  )}
                  {canStop && (
                    <ContextMenuItem
                      disabled={busy || stopping}
                      onSelect={stop}
                    >
                      {chat ? "Stop " + agent : "Stop"}
                    </ContextMenuItem>
                  )}
                  {reference && (
                    <TodayTicketCopy
                      reference={reference}
                      title={
                        row.kind === "run"
                          ? (row.run.ticket?.title ?? title)
                          : title
                      }
                    />
                  )}
                </>
              )}
            >
              <li
                className="today-row-divider"
                data-work-key={key}
                tabIndex={-1}
                onKeyDown={(event) => {
                  if (event.key !== "Escape" || !open) return;
                  event.stopPropagation();
                  setExpanded(undefined);
                  event.currentTarget.querySelector("button")?.focus();
                }}
              >
                <div className="today-row-main py-1">
                  <span className="relative inline-flex items-center justify-center">
                    {row.kind === "run" ? (
                      <DesktopIcon name="Workflow" size={16} />
                    ) : (
                      <HarnessMark
                        harness={chat?.harness_id}
                        name={agent}
                        decorative
                      />
                    )}
                    {chat && (
                      <span
                        className="absolute end-0 bottom-0"
                        aria-hidden="true"
                      >
                        <StatusDot tone="positive" />
                      </span>
                    )}
                  </span>
                  {row.kind === "chat" ? (
                    <button
                      type="button"
                      className="rounded-sm py-1 text-start text-sm focus-visible:ring-2 focus-visible:ring-ring"
                      aria-label={title}
                      aria-expanded={open}
                      onClick={() => setExpanded(open ? undefined : key)}
                    >
                      {line}
                    </button>
                  ) : row.kind === "run" && openRun ? (
                    <button
                      type="button"
                      className="rounded-sm py-1 text-start text-sm focus-visible:ring-2 focus-visible:ring-ring"
                      onClick={() => openRun(row.run.id)}
                    >
                      {line}
                    </button>
                  ) : reference && onOpenTicket ? (
                    <button
                      type="button"
                      className="rounded-sm py-1 text-start text-sm focus-visible:ring-2 focus-visible:ring-ring"
                      onClick={() => onOpenTicket(reference)}
                    >
                      {line}
                    </button>
                  ) : (
                    <span className="py-1 text-sm">{line}</span>
                  )}
                  {unconfirmed && chat ? (
                    <Button variant="ghost" size="sm" onClick={openChat}>
                      Open Chat
                    </Button>
                  ) : canSchedule ? (
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={busy}
                      onClick={scheduleContinue}
                    >
                      Continue at {formatTime(reset)}
                    </Button>
                  ) : (
                    canStop && (
                      <Button
                        variant="ghost"
                        size="compact"
                        className="-me-2.5"
                        aria-label={"Stop " + title}
                        disabled={busy || stopping}
                        onClick={stop}
                      >
                        {pending === key || stopping ? "Stopping…" : "Stop"}
                      </Button>
                    )
                  )}
                </div>
                {open && chat && (
                  <div className="today-row-details space-y-2 pb-3 text-sm">
                    {chat.preview && (
                      <p className="line-clamp-8 wrap-anywhere whitespace-pre-wrap">
                        {chat.preview}
                      </p>
                    )}
                    {!unconfirmed && (
                      <TodayMessage
                        label={"Message " + agent}
                        disabled={busy || sending.pending || stopping}
                        send={(words) => chats.queue(chat.id, words)}
                        sendNow={(words) => chats.send(chat.id, words)}
                        perform={message}
                      />
                    )}
                    <div className="flex flex-wrap gap-2">
                      <Button variant="outline" size="sm" onClick={openChat}>
                        Open Chat
                      </Button>
                      {reference && onOpenTicket && (
                        <Button
                          variant="ghost"
                          size="sm"
                          onClick={() => onOpenTicket(reference)}
                        >
                          Open ticket
                        </Button>
                      )}
                    </div>
                  </div>
                )}
              </li>
            </ContextMenuTarget>
          );
        })}
      </ul>
      {visible.length < rows.length && (
        <Button variant="ghost" size="sm" onClick={() => setHidden(new Set())}>
          Show {rows.length - visible.length} more at work
        </Button>
      )}
    </section>
  );
}

function workingDetail(row: TodayWorkRow, now: number, reset: Date | null) {
  const minutes = Math.max(
    0,
    Math.floor((now - Date.parse(row.lastWord)) / 60_000),
  );
  if (row.kind === "elsewhere") {
    const age =
      minutes < 1
        ? "just now"
        : minutes < 60
          ? `${minutes} min ago`
          : `${Math.floor(minutes / 60)} hr ago`;
    return `${row.device ? `On ${row.device}.` : "Outside ticketd."} Last word ${age}`;
  }
  if (row.kind === "run")
    return row.run.status === "queued"
      ? "Waiting for another run to end"
      : (row.run.ticket?.title ?? "Running");
  if (row.chat.continue_at)
    return `Continues at ${formatTime(new Date(row.chat.continue_at))}`;
  if (reset) return `Usage limit until ${formatTime(reset)}`;
  if (row.chat.status.rank === "monitoring")
    return row.chat.status.detail || "Background tasks still running";
  if (minutes >= 10) return `No word for ${minutes} min`;
  return (
    row.chat.current_step ?? row.chat.status.detail ?? row.chat.status.word
  );
}
