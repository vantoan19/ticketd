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
  const [folded, setFolded] = useState(true);
  const [expanded, setExpanded] = useState<string>();
  const [focusOrder, setFocusOrder] = useState<string[]>();
  const [pending, setPending] = useState<string>();
  const chats = useChatClient();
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
    setFolded(false);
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
  const visible = folded && rows.length > 7 ? ordered.slice(0, 5) : ordered;
  if (!rows.length) return null;

  async function perform(
    row: TodayWorkRow,
    action: () => Promise<unknown>,
    message: string,
  ) {
    setPending(row.key);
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
      });
    } finally {
      setPending(undefined);
    }
  }

  return (
    <section className="mt-8" aria-label="Agents at work">
      <h3 className="mb-2 text-sm font-medium">
        Working now{" "}
        <span className="ms-1 text-xs text-muted-foreground">
          {rows.length}
        </span>
      </h3>
      <ul
        aria-label="Working now"
        ref={list}
        onFocus={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget)) {
            setFocusOrder(ordered.map(({ key }) => key));
            // Keep the row being read visible if a new arrival crosses the fold threshold.
            if (visible.length > 5) setFolded(false);
          }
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
          const detail = workingDetail(row, now, reset);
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
              <span className="block wrap-anywhere font-medium">{title}</span>
              <span className="block wrap-anywhere text-xs font-normal text-muted-foreground">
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
            <li
              key={key}
              className="border-b border-border last:border-b-0"
              data-work-key={key}
              tabIndex={-1}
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
                {chat && reset && !chat.continue_at ? (
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={disabled || Boolean(pending)}
                    onClick={() =>
                      void perform(
                        row,
                        () =>
                          chats.scheduleContinue(chat.id, reset.toISOString()),
                        `${agent} will continue at ${formatTime(reset)}`,
                      )
                    }
                  >
                    Continue at {formatTime(reset)}
                  </Button>
                ) : (
                  (chat || row.kind === "run") && (
                    <Button
                      variant="ghost"
                      size="sm"
                      aria-label={`Stop ${title}`}
                      disabled={
                        disabled ||
                        Boolean(pending) ||
                        chat?.status.word === "Stopping"
                      }
                      onClick={() =>
                        void perform(
                          row,
                          () =>
                            row.kind === "run"
                              ? automationsClient.stopRun(row.run.id)
                              : chats.stop(
                                  row.kind === "chat" ? row.chat.id : "",
                                ),
                          row.kind === "run"
                            ? "The run stopped"
                            : `${agent} stopped`,
                        )
                      }
                    >
                      Stop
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
          );
        })}
      </ul>
      {visible.length < rows.length && (
        <Button variant="ghost" size="sm" onClick={() => setFolded(false)}>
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
