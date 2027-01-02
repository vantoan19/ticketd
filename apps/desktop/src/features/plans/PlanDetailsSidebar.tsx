import { listed } from "./review/words";
import { agentsRead } from "@/features/agents/reads";
import { ListPlus, MessagesSquare } from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useContext, useMemo, useState, type ReactNode } from "react";
import { DocumentNavigation } from "@/features/documents/navigation";
import { planReviewRead } from "./review/reads";
import type { PlanReview } from "@/lib/api/plan-reviews";
import { MainObjectDetailsSection } from "@/features/tabs/MainObjectWorkspace";
import {
  useActiveMainObjectDocumentId,
  useMainObjectDocumentOpener,
} from "@/features/tabs/document-tab-opener";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { progressBrief } from "@/features/tickets/progress-brief";
import type { Attachment } from "@/lib/api/attachments";
import type { PlanActivity, Plan, View } from "@/lib/api/plans";
import { agoSentence, compactAgo } from "@/lib/format";
import { firstSentence } from "@/lib/plain-text";
import { useNow } from "@/lib/use-now";
import { skip, useRead } from "@/lib/workspace-reads";
import { fileType } from "@/features/attachments/file-words";
import { planActivityRead } from "./plan-activity-read";
import { overviewWork } from "./plan-overview-work";
import { useRecordShown } from "./plan-record-shown";
import { usePlanFeed } from "./record/use-plan-record";
import { usePlanOverviewFiles } from "./usePlanOverviewFiles";
import "./plan-details.css";

const MAX_RECENT_CHANGES = 5;

/** A section's right-hand note, on the label row as the shell's count is. */
function Meta({ children }: { children: ReactNode }) {
  return <span className="plan-details-meta">{children}</span>;
}

function ago(timestamp: string, now: number) {
  return compactAgo(timestamp, now);
}

/** A change's headline and what it did to which ticket. */
function changeText(event: PlanActivity): [headline: string, did: string] {
  switch (event.kind) {
    case "update":
      return [firstSentence(event.brief) || event.title, "Updated"];
    case "joined":
      return [event.title, "Joined"];
    case "status":
      return [event.title, event.to_project_status?.name ?? event.to];
  }
}

const BLOCKERS_SHOWN = 3;
// A long list of files folds to its first five.
const FILES_SHOWN = 5;
const FILES_FOLD_ABOVE = 9;

/**
 * Plan's own Details panel (Design v4 plan boards): Progress, Spec, Latest
 * update, Recent changes and Files from tickets, in the shell's sections.
 * Progress, Recent changes and Files from tickets read the member tickets
 * through the existing Plan APIs; Spec and Latest update are the Plan's own.
 * Files from tickets is a separate, labelled group, so a Plan's own files never
 * include a member's (ADR 0043).
 */
/** Where your answer to a Plan reviewed once stands; nothing otherwise. */
function yourReview(
  review: PlanReview | undefined,
  agent: string | undefined,
  now: number,
) {
  if (!review || (!review.once && !review.accepted)) return null;
  const { accepted, changed, report, request, open } = review;
  let state: string | null = null;
  let icon: "Check" | "RotateCcw" | "Undo2" | "review" = "review";
  if (changed) {
    state = "Changed after you accepted";
    icon = "RotateCcw";
  } else if (accepted) {
    state = `Accepted ${agoSentence(accepted.accepted_at, now)}`;
    icon = "Check";
  } else if (request) {
    state = `You asked for a change · ${request.reference}`;
    icon = "Undo2";
  } else if (report?.current)
    state = `Waits for you · reported ${agoSentence(report.written_at, now)}`;
  else if (open.length > 0) {
    const when =
      open.length > 3
        ? "every ticket is"
        : `${listed(open.map(({ reference }) => reference))} ${open.length > 1 ? "are" : "is"}`;
    state = `${agent ?? "The Agent"} reports when ${when} done`;
  }
  return {
    how: review.once ? "Once, at the end" : "Ticket by ticket",
    now: state,
    icon,
  };
}

export function PlanDetailsSidebar({
  plan,
  view,
  failed = false,
  showLatestUpdate = true,
  onNavigate,
  onOpenFile,
  onOpenTicket,
}: {
  plan: Plan;
  view: View | null;
  /** The Plan could not be read. */
  failed?: boolean;
  /** False where an Overview can show the Plan's record beside Details. */
  showLatestUpdate?: boolean;
  /** Called after navigating from a docked popover so it closes cleanly. */
  onNavigate?: (() => void) | undefined;
  /** Opens a member ticket's file in the Plan's Tabs panel. */
  onOpenFile?: ((file: Attachment) => void) | undefined;
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  const openDocument = useContext(DocumentNavigation);
  const openDocumentInTabs = useMainObjectDocumentOpener();
  const activeDocumentId = useActiveMainObjectDocumentId();
  const now = useNow();
  const recordShown = useRecordShown(plan.id);
  const latestHere = showLatestUpdate || !recordShown;
  const feed = usePlanFeed(plan.id, false, latestHere);
  const activity = useRead(
    planActivityRead,
    plan.archived || !view?.members.length ? skip : plan.id,
  );
  const work = useMemo(() => (view ? overviewWork(view) : null), [view]);
  const files = usePlanOverviewFiles(
    view?.members.length ? plan.id : null,
    work,
  );

  const openDoc = (id: string, heading: string) => {
    onNavigate?.();
    if (openDocumentInTabs) {
      openDocumentInTabs(id, { title: heading });
    } else {
      openDocument?.(id, `Back to ${plan.name}`);
    }
  };

  // What came with the Plan stands until the review's own read answers.
  const review = useRead(planReviewRead, plan.id).value ?? view?.review;
  const agents = useRead(agentsRead, null).value;
  const reviewState = yourReview(
    review,
    agents?.find(({ id }) => id === review?.agent)?.name,
    now,
  );
  const counts = view?.counts ?? null;
  const ready = work?.sections.ready.length ?? 0;
  const blocked = work?.sections.blocked.length ?? 0;
  const held = work?.sections.held.length ?? 0;
  const total = counts
    ? counts.todo + counts.in_progress + counts.in_review + counts.done
    : 0;
  const bar = counts
    ? ([
        ["done", counts.done, "done"],
        ["review", counts.in_review, "in review"],
        ["progress", counts.in_progress, "in progress"],
        ["ready", ready, "ready"],
        ["blocked", blocked, "blocked"],
        ["held", held, "held by source"],
        // Before the work loads, the rest is just what is left to do.
        ...(work ? [] : [["todo", counts.todo, "to do"] as const]),
      ] as const)
    : [];
  let newest = Number.NEGATIVE_INFINITY;
  for (const member of view?.members ?? []) {
    for (const timestamp of [
      member.updated_at,
      member.latest_update?.reported_at,
    ]) {
      const epoch = timestamp ? Date.parse(timestamp) : Number.NaN;
      if (Number.isFinite(epoch)) newest = Math.max(newest, epoch);
    }
  }
  const moved = Number.isFinite(newest)
    ? agoSentence(new Date(newest).toISOString(), now)
    : null;

  const specId = view?.plan.spec_document_id ?? null;
  const spec = (view?.documents ?? []).find(
    (doc) => doc.id === specId && !doc.trashed,
  );
  const latest = (feed.entries ?? []).find(
    (entry) => entry.type === "authored",
  );
  const changes = (activity.value ?? []).slice(0, MAX_RECENT_CHANGES);
  // Documents that came out of a ticket read as that ticket's files too.
  const ticketDocuments = (view?.documents ?? []).filter(
    (doc) => !doc.trashed && doc.id !== specId && doc.origin_ticket?.trim(),
  );
  const blockers = useMemo(() => {
    const blocked = work?.sections.blocked ?? [];
    const byRef = new Map<
      string,
      {
        reference: string;
        title: string;
        status: View["members"][number]["status"];
        project_status?:
          { id: string; name: string; color: string } | undefined;
        dependents: string[];
      }
    >();
    for (const item of blocked) {
      for (const blocker of item.waitsOn) {
        const existing = byRef.get(blocker.reference);
        if (existing) {
          if (!existing.dependents.includes(item.ticket.reference))
            existing.dependents.push(item.ticket.reference);
        } else {
          byRef.set(blocker.reference, {
            reference: blocker.reference,
            title: blocker.title,
            status: blocker.status,
            project_status: blocker.project_status,
            dependents: [item.ticket.reference],
          });
        }
      }
    }
    return [...byRef.values()].sort(
      (a, b) => b.dependents.length - a.dependents.length,
    );
  }, [work]);
  const [allBlockers, setAllBlockers] = useState(false);
  const memberFiles = files.groups.flatMap((group) =>
    group.files.map((file) => ({ file, reference: group.reference })),
  );
  const [allFiles, setAllFiles] = useState(false);
  const fileCount = ticketDocuments.length + memberFiles.length;
  const folds = fileCount > FILES_FOLD_ABOVE;
  const fileLimit = allFiles || !folds ? fileCount : FILES_SHOWN;

  return (
    <div className="main-details-scroll" data-plan-details-body="">
      <MainObjectDetailsSection
        title="Progress"
        actions={moved ? <Meta>{moved}</Meta> : undefined}
      >
        {counts ? (
          <>
            <div className="plan-details-note">
              {counts.done} of {total} done
            </div>
            <div className="plan-details-bar-wrap">
              <span
                className="plan-details-bar"
                role="img"
                aria-label={`${counts.done} of ${total} done`}
              >
                {bar.map(
                  ([tone, count]) =>
                    count > 0 && (
                      <span
                        key={tone}
                        data-tone={tone}
                        style={{ flexGrow: count, flexBasis: 0 }}
                      />
                    ),
                )}
              </span>
            </div>
            <ul
              className="plan-details-legend"
              aria-label="Plan progress counts"
            >
              {bar.map(
                ([tone, count, label]) =>
                  tone !== "done" &&
                  count > 0 && (
                    <li key={tone} className="plan-details-legend-item">
                      <span
                        className="plan-details-dot"
                        data-tone={tone}
                        aria-hidden="true"
                      />
                      {count} {label}
                    </li>
                  ),
              )}
            </ul>
          </>
        ) : (
          <p className="main-details-empty">
            {failed ? "Not available" : "Loading progress…"}
          </p>
        )}
      </MainObjectDetailsSection>

      {blockers.length > 0 && (
        <MainObjectDetailsSection
          title="Blockers"
          actions={<Meta>{blockers.length}</Meta>}
        >
          <ul className="main-details-list" aria-label="Plan blockers">
            {blockers
              .slice(0, allBlockers ? undefined : BLOCKERS_SHOWN)
              .map((blocker) => (
                <li key={blocker.reference}>
                  <button
                    type="button"
                    className="main-details-row plan-block"
                    onClick={() => {
                      onNavigate?.();
                      onOpenTicket?.(blocker.reference);
                    }}
                  >
                    <span className="main-details-row-icon" aria-hidden="true">
                      <StatusIcon
                        status={blocker.status}
                        own={blocker.project_status}
                        size={14}
                        decorative
                      />
                    </span>
                    <span className="main-details-row-label">
                      <strong>{blocker.title}</strong>
                      <small>
                        {blocker.reference}
                        {" · Blocks "}
                        {blocker.dependents.length === 1
                          ? blocker.dependents[0]
                          : `${blocker.dependents.length} tickets`}
                      </small>
                    </span>
                  </button>
                </li>
              ))}
          </ul>
          {blockers.length > BLOCKERS_SHOWN && (
            <button
              type="button"
              className="main-details-row show-blocks"
              aria-expanded={allBlockers}
              onClick={() => setAllBlockers(!allBlockers)}
            >
              {allBlockers
                ? "Show fewer"
                : `Show ${blockers.length - BLOCKERS_SHOWN} more`}
            </button>
          )}
        </MainObjectDetailsSection>
      )}

      {reviewState && (
        <MainObjectDetailsSection title="Your review">
          <div className="plan-details-review">
            {reviewState.icon === "review" ? (
              <StatusIcon
                status="In review"
                color="purple"
                size={14}
                decorative
              />
            ) : (
              <DesktopIcon name={reviewState.icon} size={14} />
            )}
            <span>{reviewState.how}</span>
            {reviewState.now && <small>{reviewState.now}</small>}
          </div>
        </MainObjectDetailsSection>
      )}

      {spec && (
        <MainObjectDetailsSection title="Spec">
          <ul className="main-details-list" aria-label="Plan spec">
            <li>
              <button
                type="button"
                className="main-details-row"
                data-document-id={spec.id}
                aria-current={activeDocumentId === spec.id ? "true" : undefined}
                onClick={() => openDoc(spec.id, spec.heading)}
              >
                <span className="main-details-row-icon" aria-hidden="true">
                  <DesktopIcon name="FileText" size={14} />
                </span>
                <span className="main-details-row-label">{spec.heading}</span>
              </button>
            </li>
          </ul>
        </MainObjectDetailsSection>
      )}

      {latestHere && latest?.type === "authored" && (
        <MainObjectDetailsSection
          title="Latest update"
          actions={<Meta>{ago(latest.update.reported_at, now)}</Meta>}
        >
          <p className="plan-details-note">
            {progressBrief(latest.update.brief)}
          </p>
        </MainObjectDetailsSection>
      )}

      {changes.length > 0 && (
        <MainObjectDetailsSection title="Recent changes">
          <ul className="main-details-list" aria-label="Recent ticket changes">
            {changes.map((event) => (
              <li key={`${event.reference}:${event.kind}:${event.timestamp}`}>
                <button
                  type="button"
                  className="main-details-row"
                  onClick={() => {
                    onNavigate?.();
                    onOpenTicket?.(event.reference);
                  }}
                >
                  <span className="main-details-row-icon" aria-hidden="true">
                    {event.kind === "status" ? (
                      <StatusIcon
                        status={event.to}
                        own={event.to_project_status}
                        size={14}
                        decorative
                      />
                    ) : event.kind === "joined" ? (
                      <ListPlus size={14} />
                    ) : (
                      <MessagesSquare size={14} />
                    )}
                  </span>
                  <span className="main-details-row-label">
                    <span className="plan-event">
                      <strong>{changeText(event)[0]}</strong>
                      <small>
                        {event.reference} · {changeText(event)[1]}
                      </small>
                    </span>
                  </span>
                  <span className="main-details-row-meta">
                    {compactAgo(event.timestamp, now)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </MainObjectDetailsSection>
      )}

      {fileCount > 0 && (
        <MainObjectDetailsSection title="Files from tickets" count={fileCount}>
          <ul className="main-details-list" aria-label="Files from tickets">
            {ticketDocuments.slice(0, fileLimit).map((doc) => (
              <li key={doc.id}>
                <button
                  type="button"
                  className="main-details-row"
                  data-document-id={doc.id}
                  aria-current={
                    activeDocumentId === doc.id ? "true" : undefined
                  }
                  onClick={() => openDoc(doc.id, doc.heading)}
                >
                  <span className="main-details-row-icon" aria-hidden="true">
                    <DesktopIcon name="FileText" size={14} />
                  </span>
                  <span className="main-details-row-label">{doc.heading}</span>
                  <span className="main-details-row-meta">
                    {doc.origin_ticket}
                  </span>
                </button>
              </li>
            ))}
            {memberFiles
              .slice(0, Math.max(0, fileLimit - ticketDocuments.length))
              .map(({ file, reference }) => (
                <li key={`${reference}:${file.id}`}>
                  <button
                    type="button"
                    className="main-details-row"
                    onClick={() => {
                      onNavigate?.();
                      onOpenFile?.(file);
                    }}
                  >
                    <span className="main-details-row-icon" aria-hidden="true">
                      {fileType(file.original_filename).family === "image" ? (
                        <DesktopIcon name="Image" size={14} />
                      ) : (
                        <DesktopIcon name="FileText" size={14} />
                      )}
                    </span>
                    <span className="main-details-row-label">
                      {file.display_name}
                    </span>
                    <span className="main-details-row-meta">{reference}</span>
                  </button>
                </li>
              ))}
            {folds && (
              <li>
                <button
                  type="button"
                  className="main-details-row show-blocks"
                  aria-expanded={allFiles}
                  onClick={() => setAllFiles(!allFiles)}
                >
                  {allFiles
                    ? "Show fewer"
                    : `Show ${fileCount - FILES_SHOWN} more`}
                </button>
              </li>
            )}
          </ul>
        </MainObjectDetailsSection>
      )}
    </div>
  );
}
