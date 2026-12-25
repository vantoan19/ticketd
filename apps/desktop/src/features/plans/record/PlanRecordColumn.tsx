import { LinkedArtifacts } from "@/features/artifacts/organize/LinkedArtifacts";
import {
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  type ReactNode,
  useContext,
} from "react";
import { DocumentNavigation } from "@/features/documents/navigation";
import { PlanEmptyState } from "../PlanEmptyState";
import { Plus } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { WaitingGate } from "@/components/ui/waiting";
import { useWaitingDelay } from "@/lib/waiting";
import type { PlanUpdate } from "@/lib/api/plan-records";
import { plansClient, type View } from "@/lib/api/plans";
import { useWrote } from "@/lib/workspace-reads";
import type { PlanViewState } from "../usePlanView";
import { PlanActivity } from "./PlanActivity";
import { PlanEvidence } from "./PlanEvidence";
import { PlanFiles } from "./PlanFiles";
import { PlanLatestCard } from "./PlanLatestCard";
import { usePlanUpdateShortcut } from "./usePlanUpdateShortcut";
import { usePlanFeed, usePlanRecord } from "./use-plan-record";
import "./plan-record.css";

export type PlanRecordColumnProps = {
  view: View;
  state: PlanViewState;
  head: ReactNode;
  wrapUp: ReactNode;
  /** The Plan tab is alone on screen, so it says how to begin. */
  start?: boolean;
  visible: boolean;
  shortcutsActive: boolean;
  onUnreadChange?: (unread: boolean) => void;
};

type Visit = { planId: string; through: string | null; unread: boolean };

/**
 * The Plan's own record, on the left of the Overview: what the run last said,
 * its Implementation evidence, its Files & Documents and its Activity. Every
 * section reads Plan-owned records only; a member ticket's pull requests,
 * files and updates are never mixed in. The shell supplies the title, Purpose
 * and wrap-up callout, and owns scrolling.
 */
export function PlanRecordColumn({
  view,
  state,
  head,
  wrapUp,
  start = false,
  visible,
  shortcutsActive,
  onUnreadChange,
}: PlanRecordColumnProps) {
  const planId = view.plan.id;
  const wrote = useWrote();
  const [activityAsked, setActivityAsked] = useState<string | null>(null);
  const { record, failure, loading, reload } = usePlanRecord(planId);
  const activityEmpty =
    record !== null &&
    record.update_count === 0 &&
    record.event_count === 0 &&
    activityAsked !== planId;
  // Start the feed together with the record before `record` settles; fold away if empty.
  usePlanFeed(planId, false, !record || !activityEmpty);
  const slow = useWaitingDelay(loading, planId);
  const [visit, setVisit] = useState<Visit | null>(null);
  const [cardRead, setCardRead] = useState<string | null>(null);
  const [composeRequest, setComposeRequest] = useState(0);
  const openDocument = useContext(DocumentNavigation);
  const spec = view.documents.find(
    (doc) => doc.id === view.plan.spec_document_id && !doc.trashed,
  );
  const [evidenceRequest, setEvidenceRequest] = useState(0);
  const evidenceTrigger = useRef<HTMLButtonElement>(null);
  const [fileRequest, setFileRequest] = useState(0);
  // The first read of a visit decides what is new; later reads never move it.
  if (record && visit?.planId !== planId)
    setVisit({
      planId,
      through: record.seen_through,
      unread: record.unread,
    });
  const latest = record?.latest_update ?? null;
  // Mark the latest update read once per update while the column is on screen.
  const marked = useRef<string | null>(null);
  const unread = record?.unread ?? false;
  const latestId = latest?.activity_id ?? null;
  const latestAt = latest?.reported_at ?? null;
  useEffect(() => {
    if (!visible || !unread || !latestId || !latestAt) return;
    if (marked.current === `${planId}:${latestId}`) return;
    marked.current = `${planId}:${latestId}`;
    void plansClient
      .markUpdatesRead(planId, latestAt)
      .then(reload)
      .catch(() => {
        marked.current = null;
      });
  }, [visible, unread, latestId, latestAt, planId, reload]);
  const report = useEffectEvent((next: boolean) => onUnreadChange?.(next));
  useEffect(() => {
    if (record) report(record.unread);
  }, [record?.unread]); // eslint-disable-line react-hooks/exhaustive-deps

  const isNew = (update: PlanUpdate) =>
    visit !== null &&
    visit.unread &&
    (visit.through === null || update.reported_at > visit.through);
  const showNew = Boolean(visit?.unread) && cardRead !== latestId;

  function jumpToActivity() {
    if (latestId) setCardRead(latestId);
    const section = document.getElementById(`plan-record-activity-${planId}`);
    if (!section) return;
    const reduced =
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    section.scrollIntoView?.({
      behavior: reduced ? "auto" : "smooth",
      block: "start",
    });
    section
      .querySelector<HTMLElement>("[data-focus-target]")
      ?.focus({ preventScroll: true });
  }
  function writeUpdate() {
    setActivityAsked(planId);
    setComposeRequest((count) => count + 1);
  }
  usePlanUpdateShortcut(visible && shortcutsActive, writeUpdate);

  const evidenceEmpty = record !== null && record.evidence.total === 0;
  const filesEmpty =
    record !== null && record.files.length === 0 && view.documents.length === 0;
  const quiet =
    record !== null && (evidenceEmpty || filesEmpty || activityEmpty);
  const refresh = () => {
    void wrote();
  };

  return (
    <section
      className="plan-record-column"
      data-testid="plan-record-column"
      aria-label="Plan record"
    >
      {head}
      {wrapUp}
      {start && view.members.length === 0 && view.documents.length > 0 && (
        <PlanEmptyState
          variant="overview"
          view={view}
          onAdd={() => state.setAdding(true)}
          onReadSpec={
            spec && (() => openDocument?.(spec.id, `Back to ${view.plan.name}`))
          }
        />
      )}
      {failure && (
        <FailureAlert size="compact" failure={failure} onRetry={reload} />
      )}
      <WaitingGate when={loading && slow}>
        <div
          className="plan-record-loading"
          role="status"
          aria-label="Loading the Plan record"
        >
          <Skeleton className="h-4 w-1/2" />
          <Skeleton className="h-4 w-5/6" />
        </div>
      </WaitingGate>
      {record && latest && (
        <PlanLatestCard
          update={latest}
          count={record.update_count}
          unread={showNew}
          onJump={jumpToActivity}
        />
      )}
      {quiet && (
        <div className="ticket-add-row">
          {activityEmpty && (
            <Button variant="ghost" size="compact" onClick={writeUpdate}>
              <Plus data-icon="inline-start" aria-hidden="true" />
              Post update
            </Button>
          )}
          {evidenceEmpty && (
            <Button
              ref={evidenceTrigger}
              variant="ghost"
              size="compact"
              onClick={() => setEvidenceRequest((count) => count + 1)}
            >
              <Plus data-icon="inline-start" aria-hidden="true" />
              Add evidence
            </Button>
          )}
          {(filesEmpty || (activityEmpty && evidenceEmpty)) && (
            <Button
              variant="ghost"
              size="compact"
              onClick={() => setFileRequest((count) => count + 1)}
            >
              <Plus data-icon="inline-start" aria-hidden="true" />
              Add file
            </Button>
          )}
        </div>
      )}
      {record && (
        <>
          <PlanEvidence
            key={planId}
            planId={planId}
            evidence={record.evidence}
            folded={evidenceEmpty}
            addRequest={evidenceRequest}
            addTrigger={evidenceTrigger}
            onChanged={refresh}
          />
          <PlanFiles
            view={view}
            state={state}
            files={record.files}
            folded={filesEmpty}
            fileRequest={fileRequest}
            onChanged={refresh}
          />
          <LinkedArtifacts owner={{ kind: "plan", record: planId }} />
          <PlanActivity
            planId={planId}
            archived={view.plan.archived}
            updateCount={record.update_count}
            folded={activityEmpty}
            composeRequest={composeRequest}
            isNew={isNew}
            onPosted={(update) =>
              setVisit((previous) =>
                previous
                  ? {
                      ...previous,
                      through:
                        previous.through === null ||
                        update.reported_at > previous.through
                          ? update.reported_at
                          : previous.through,
                    }
                  : previous,
              )
            }
            onChanged={refresh}
          />
        </>
      )}
    </section>
  );
}
