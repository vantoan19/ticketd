import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useCallback, useEffect, useRef, useState } from "react";
import { Tooltip } from "@/components/ui/tooltip";
import { Item } from "@/components/ui/item";
import { ArrowUpRight, Copy, History } from "lucide-react";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useCopyText } from "@/components/ui/use-copy-text";
import { EmptyState } from "@/components/ui/empty-state";
import { enter } from "@/components/ui/enter";
import { StatusDot } from "@/components/ui/status-dot";
import {
  useGroupedListFocus,
  type GroupedListItemProps,
} from "@/components/ui/use-grouped-list";
import {
  automationsClient,
  reported,
  type ReportRead,
  type Automation,
  type AutomationRun,
  type ListedRun,
} from "@/features/automations/client";
import {
  runsByDay,
  LONG_LIST,
  runsByNeed,
  runStatusText,
} from "@/features/automations/runs-model";
import { chatTime } from "@/features/chats/model";
import { useOnWorkspaceChange } from "@/lib/workspace-change";

/**
 * The mark beside a run: an icon in its status color. The word is always there
 * too. An answered Needs attention run is grey: it asks nothing any more.
 */
export function RunMark({
  run,
  size = 14,
  dot,
}: {
  /** 15 on a row of the list, 14 in a run's header. */
  size?: 14 | 15;
  dot?: 8;
  run: Pick<AutomationRun, "status" | "answer">;
}) {
  switch (run.status) {
    case "queued":
      // Grey wherever it is drawn, not the color of the text around it.
      return (
        <span className="contents text-muted-foreground">
          <DesktopIcon name="Clock" size={size} />
        </span>
      );
    case "running":
      return (
        <span className="contents text-status-unread">
          <DesktopIcon name="LoaderCircle" size={size} />
        </span>
      );
    case "completed":
      return (
        <span className="contents text-status-ready">
          <DesktopIcon name="CircleCheck" size={size} />
        </span>
      );
    case "needs_attention":
      return (
        <StatusDot
          tone={run.answer ? "neutral" : "attention"}
          size={dot ?? 6}
        />
      );
    case "taken_over":
      return (
        <span className="contents text-violet">
          <DesktopIcon name="UserRound" size={size} />
        </span>
      );
  }
}

/** One run as a row: the ticket it acts on, when, and where it stands. */
function RunRow({
  run,
  current = false,
  automationName,
  keyboard,
  onOpen,
}: {
  run: AutomationRun;
  /** It is the run open beside the list. */
  current?: boolean;
  /** Named on the row where runs of several Automations are listed. */
  automationName?: string;
  keyboard: GroupedListItemProps;
  onOpen: (runId: string) => void;
}) {
  const title = run.ticket ? run.ticket.reference : "No ticket";
  // Among runs of several Automations, one without a ticket goes by its
  // Automation's name, and the line below says that there is none.
  const automation =
    automationName === undefined
      ? undefined
      : automationName.trim() || "New Automation";
  return (
    <li>
      <ContextMenuTarget
        label={`Run on ${title} actions`}
        selected={current}
        menu={() => <RunRowActions onOpen={() => onOpen(run.id)} id={run.id} />}
      >
        <Item asChild variant="navigator">
          <button
            type="button"
            className="chat-row"
            aria-current={current ? "true" : undefined}
            data-run-id={run.id}
            {...keyboard}
            onClick={() => onOpen(run.id)}
            {...(run.needs_you && { "data-attention": "" })}
          >
            <span className="chat-row-mark">
              <RunMark run={run} size={15} />
            </span>
            <Tooltip
              overflowOnly
              content={
                run.ticket
                  ? `${run.ticket.reference} ${run.ticket.title}`
                  : (automation ?? "No ticket")
              }
            >
              <span className="chat-row-title">
                {run.ticket ? (
                  <>
                    <span className="auto-ref">{run.ticket.reference}</span>{" "}
                    {run.ticket.title}
                  </>
                ) : (
                  (automation ?? "No ticket")
                )}
              </span>
            </Tooltip>
            <time className="chat-row-time" dateTime={run.created_at}>
              {chatTime(run.created_at)}
            </time>
            <span className="chat-row-sub">
              <span>
                {run.needs_you ? (
                  <strong>{runStatusText(run)}</strong>
                ) : (
                  runStatusText(run)
                )}
              </span>
              {automation === undefined ? (
                run.reason && (
                  <Tooltip overflowOnly content={run.reason}>
                    <span>{run.reason}</span>
                  </Tooltip>
                )
              ) : run.ticket ? (
                <Tooltip overflowOnly content={automation}>
                  <span>{automation}</span>
                </Tooltip>
              ) : (
                <span>No ticket</span>
              )}
            </span>
          </button>
        </Item>
      </ContextMenuTarget>
    </li>
  );
}

/** A run row's actions: Open run, then Copy run ID. */
function RunRowActions({ id, onOpen }: { id: string; onOpen: () => void }) {
  const { Item, Separator, Shortcut, kind } = useMenuParts();
  const copy = useCopyText();
  return (
    <>
      <Item onSelect={onOpen}>
        <ArrowUpRight aria-hidden="true" />
        Open run
        {kind === "context" && <Shortcut>↵</Shortcut>}
      </Item>
      <Separator />
      <Item onSelect={() => copy("run ID", id)}>
        <Copy aria-hidden="true" />
        Copy run ID
      </Item>
    </>
  );
}

const KEPT = "Runs are kept for 90 days, on this desktop only.";

/**
 * The runs of every Automation, under what they ask of the person: going now,
 * waiting on them, or over. `runs` arrive newest first.
 */
export function AllRunsList({
  runs,
  openId,
  onOpen,
}: {
  runs: ListedRun[];
  openId: string | null;
  onOpen: (runId: string) => void;
}) {
  const list = useRef<HTMLDivElement>(null);
  const groups = runsByNeed(runs);
  const focus = useGroupedListFocus(
    list,
    groups.flatMap((group) => group.runs.map((run) => run.id)),
    "list-move",
    openId ?? undefined,
  );
  if (runs.length === 0)
    return <EmptyState size="hint" className="my-12" title="No runs yet." />;
  return (
    <>
      <div ref={list} className="chat-rows" {...enter(1)}>
        {groups.map((group) => (
          <section key={group.label} aria-label={group.label}>
            <h3 className="auto-group">
              {group.label}
              {runs.length > LONG_LIST && (
                <span className="auto-group-count">{group.runs.length}</span>
              )}
            </h3>
            <ul className="auto-runs" aria-label={`Runs, ${group.label}`}>
              {group.runs.map((run) => (
                <RunRow
                  key={run.id}
                  run={run}
                  current={run.id === openId}
                  automationName={run.automation_name}
                  keyboard={focus.item(run.id)}
                  onOpen={onOpen}
                />
              ))}
            </ul>
          </section>
        ))}
      </div>
      <p className="auto-list-foot">{KEPT}</p>
    </>
  );
}

/**
 * An Automation's runs on this desktop, newest first under the day they started.
 * It follows the Workspace, so a run that starts or ends shows up by itself.
 */
export function RunsList({
  automation,
  onOpen,
  onRead,
}: {
  automation: Automation;
  /** Opens a run's own view. */
  onOpen: (runId: string) => void;
  /** How reading the runs went. */
  onRead: ReportRead;
}) {
  const [runs, setRuns] = useState<AutomationRun[] | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const focus = useGroupedListFocus(
    list,
    (runs ?? []).map((run) => run.id),
    "list-move",
  );
  const load = useCallback(
    () =>
      reported("runs", automationsClient.runs(automation.id), onRead, setRuns),
    [automation.id, onRead],
  );
  useEffect(() => void load(), [load]);
  useOnWorkspaceChange(() => void load());

  if (runs === null) return null;
  if (runs.length === 0) {
    const tag =
      automation.trigger?.kind === "tag_added" ? automation.trigger.tag : "";
    return (
      <div className="auto-empty">
        <EmptyState
          icon={<History aria-hidden />}
          title="No runs yet"
          description={
            automation.trigger?.kind === "by_hand"
              ? "It runs when you press Run now."
              : !automation.enabled
                ? "It runs once it is switched on for this desktop."
                : tag
                  ? `It runs the next time a ticket is tagged ${tag}.`
                  : automation.trigger?.kind === "schedule"
                    ? "It runs the next time its schedule comes round."
                    : "It runs the next time its trigger happens."
          }
        />
      </div>
    );
  }
  return (
    <>
      <div ref={list} className="chat-rows">
        {runsByDay(runs).map((day) => (
          <section key={day.label} aria-label={day.label}>
            <h3 className="auto-group">
              {day.label}
              {runs.length > LONG_LIST && (
                <span className="auto-group-count">{day.runs.length}</span>
              )}
            </h3>
            <ul className="auto-runs" aria-label={`Runs, ${day.label}`}>
              {day.runs.map((run) => (
                <RunRow
                  key={run.id}
                  run={run}
                  keyboard={focus.item(run.id)}
                  onOpen={onOpen}
                />
              ))}
            </ul>
          </section>
        ))}
      </div>
      <p className="auto-list-foot">{KEPT}</p>
    </>
  );
}
