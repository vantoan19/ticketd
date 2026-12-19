import { Clock, FileText } from "lucide-react";
import { useContext } from "react";
import { DocumentNavigation } from "@/features/documents/navigation";
import { MainObjectDetailsSection } from "@/features/tabs/MainObjectWorkspace";
import {
  useActiveMainObjectDocumentId,
  useMainObjectDocumentOpener,
} from "@/features/tabs/document-tab-opener";
import { progressBrief } from "@/features/tickets/progress-brief";
import type { PlanFeedEntry } from "@/lib/api/plan-records";
import type { Plan, View } from "@/lib/api/plans";
import { agoSentence } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { PlanSplitBar } from "./PlanProgress";
import { usePlanFeed } from "./record/use-plan-record";

const MAX_RECENT_CHANGES = 5;

function describePlanEvent(
  entry: Extract<PlanFeedEntry, { type: "automatic" }>,
): string {
  const { event } = entry;
  switch (event.kind) {
    case "plan_renamed":
      return `Renamed to ${event.to}`;
    case "plan_purpose_changed":
      return "Updated purpose";
    case "plan_spec_changed":
      return event.to_heading
        ? `Spec set to ${event.to_heading}`
        : "Updated spec";
    case "plan_archived_or_reactivated":
      return event.archived ? "Archived Plan" : "Reactivated Plan";
    case "plan_evidence_changed":
      return event.added
        ? `Added evidence ${event.name}`
        : `Removed evidence ${event.name}`;
  }
}

/**
 * Plan's own Details panel (`260px` inline column or docked popover when
 * remaining main width < 480px). Holds Progress, Spec, and Recent changes
 * strictly scoped to Plan-owned records (ADR 0043 Zero mixing).
 */
export function PlanDetailsSidebar({
  plan,
  view,
  onNavigate,
}: {
  plan: Plan;
  view: View | null;
  /** Called after navigating from a docked popover so it closes cleanly. */
  onNavigate?: (() => void) | undefined;
}) {
  const openDocument = useContext(DocumentNavigation);
  const openDocumentInTabs = useMainObjectDocumentOpener();
  const activeDocumentId = useActiveMainObjectDocumentId();
  const now = useNow();
  const feed = usePlanFeed(plan.id, false);

  const openDoc = (id: string, heading: string) => {
    onNavigate?.();
    if (openDocumentInTabs) {
      openDocumentInTabs(id, { title: heading });
    } else {
      openDocument?.(id, `Back to ${plan.name}`);
    }
  };

  const counts = view?.counts ?? null;
  const countable = counts
    ? counts.todo + counts.in_progress + counts.in_review + counts.done
    : 0;
  const specId = view?.plan.spec_document_id ?? null;
  const documents = view?.documents ?? [];
  const spec = documents.find((doc) => doc.id === specId && !doc.trashed);
  const otherDocs = documents.filter(
    (doc) => doc.id !== spec?.id && !doc.trashed,
  );
  const recentEntries = (feed.entries ?? []).slice(0, MAX_RECENT_CHANGES);
  const latest = (feed.entries ?? []).find(
    (entry) => entry.type === "authored",
  );

  return (
    <div className="main-details-scroll" data-plan-details-body="">
      <MainObjectDetailsSection title="Progress">
        {counts ? (
          <>
            <div className="main-details-note">
              {counts.done} of {countable} done
            </div>
            <div className="main-details-plan-bar">
              <PlanSplitBar
                name={plan.name}
                counts={counts}
                variant="summary"
              />
            </div>
            <ul
              className="main-details-legend"
              aria-label="Plan progress counts"
            >
              {(
                [
                  ["in_review", "in review", counts.in_review],
                  ["in_progress", "in progress", counts.in_progress],
                  ["todo", "to do", counts.todo],
                  ["done", "done", counts.done],
                ] as const
              ).map(([tone, label, count]) => (
                <li key={tone} className="main-details-legend-item">
                  <span
                    className="main-details-legend-dot"
                    data-tone={tone}
                    aria-hidden="true"
                  />
                  {count} {label}
                </li>
              ))}
            </ul>
          </>
        ) : (
          <p className="main-details-empty">Loading progress…</p>
        )}
      </MainObjectDetailsSection>

      <MainObjectDetailsSection
        title="Spec"
        count={spec ? 1 + otherDocs.length : otherDocs.length}
      >
        {!spec && otherDocs.length === 0 ? (
          <p className="main-details-empty">No spec linked</p>
        ) : (
          <ul
            className="main-details-list"
            aria-label="Plan spec and Documents"
          >
            {spec && (
              <li key={spec.id}>
                <button
                  type="button"
                  className="main-details-row"
                  data-document-id={spec.id}
                  aria-current={
                    activeDocumentId === spec.id ? "true" : undefined
                  }
                  onClick={() => openDoc(spec.id, spec.heading)}
                >
                  <span className="main-details-row-icon" aria-hidden="true">
                    <FileText size={14} />
                  </span>
                  <span className="main-details-row-label">{spec.heading}</span>
                  <span className="main-details-row-meta">
                    {spec.origin_ticket?.trim() || "Spec"}
                  </span>
                </button>
              </li>
            )}
            {otherDocs.map((doc) => (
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
                    <FileText size={14} />
                  </span>
                  <span className="main-details-row-label">{doc.heading}</span>
                  <span className="main-details-row-meta">
                    {doc.origin_ticket?.trim() || "Document"}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </MainObjectDetailsSection>

      {latest?.type === "authored" && (
        <MainObjectDetailsSection title="Latest update">
          <p className="main-details-note">
            {progressBrief(latest.update.brief)}
          </p>
          <p className="main-details-empty">
            {agoSentence(latest.update.reported_at, now)}
          </p>
        </MainObjectDetailsSection>
      )}

      <MainObjectDetailsSection
        title="Recent changes"
        count={recentEntries.length}
      >
        {recentEntries.length === 0 ? (
          <p className="main-details-empty">No recent changes yet</p>
        ) : (
          <ul className="main-details-list" aria-label="Recent Plan changes">
            {recentEntries.map((entry) => {
              const id =
                entry.type === "authored" ? entry.update.id : entry.event.id;
              const label =
                entry.type === "authored"
                  ? progressBrief(entry.update.brief)
                  : describePlanEvent(entry);
              const timestamp =
                entry.type === "authored"
                  ? entry.update.reported_at
                  : entry.event.occurred_at;
              return (
                <li key={id} className="main-details-row" data-static="">
                  <span className="main-details-row-icon" aria-hidden="true">
                    <Clock size={13} />
                  </span>
                  <span className="main-details-row-label">{label}</span>
                  <span className="main-details-row-meta">
                    {agoSentence(timestamp, now)}
                  </span>
                </li>
              );
            })}
          </ul>
        )}
      </MainObjectDetailsSection>
    </div>
  );
}
