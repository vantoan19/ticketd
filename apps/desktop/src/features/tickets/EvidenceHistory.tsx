import { ChevronDown, ChevronUp } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Time } from "@/components/ui/time";
import type { Evidence } from "@/lib/api/client";
import { recordActorName } from "./record-origin";
import type { useEvidenceHistory } from "./use-evidence-history";

type EvidenceHistoryProps = {
  item: Evidence;
  history: ReturnType<typeof useEvidenceHistory>;
};

export function EvidenceVersionsTrigger({
  item,
  history,
  label,
}: EvidenceHistoryProps & { label?: string | undefined }) {
  if (!item.versions?.length) return null;
  const Icon = history.isOpen(item) ? ChevronUp : ChevronDown;
  return (
    <Button
      type="button"
      size="inline"
      variant="ghost"
      data-evidence-versions-trigger=""
      aria-expanded={history.isOpen(item)}
      aria-controls={history.panelId(item)}
      onClick={() => history.toggle(item)}
    >
      {label ? `${label} · ` : ""}
      {item.versions.length + 1} versions
      <Icon data-icon="inline-end" aria-hidden="true" />
    </Button>
  );
}
export function EvidenceVersionsTimeline({
  item,
  history,
}: EvidenceHistoryProps) {
  if (!history.isOpen(item)) return null;
  return (
    <ol
      id={history.panelId(item)}
      className="evidence-versions"
      aria-label={`Versions of ${item.name}`}
    >
      {[item, ...(item.versions ?? [])].map((version, index) => (
        <li key={version.id} className="evidence-version">
          <div
            className="evidence-version-value"
            data-code={version.kind !== "verification" || undefined}
          >
            {version.value}
          </div>
          <div className="evidence-version-meta">
            {index === 0 && (
              <>
                <span>Current</span>
                <span aria-hidden="true">·</span>
              </>
            )}
            {version.editing_agent && (
              <>
                <span>{recordActorName(version.editing_agent)}</span>
                <span aria-hidden="true">·</span>
              </>
            )}
            <Time value={version.updated_at} format="ago" />
          </div>
        </li>
      ))}
    </ol>
  );
}

export function PullRequestEvidenceVersions({
  items,
  history,
}: {
  items: readonly Evidence[];
  history: ReturnType<typeof useEvidenceHistory>;
}) {
  const versioned = items.filter((item) => item.versions?.length);
  if (!versioned.length) return null;
  const open = versioned.find(history.isOpen);
  return (
    <div className="pull-request-evidence-versions">
      <div className="evidence-versions-triggers">
        {versioned.map((item) => (
          <EvidenceVersionsTrigger
            key={item.id}
            item={item}
            history={history}
            label={items.length > 1 ? item.name : undefined}
          />
        ))}
      </div>
      {open && <EvidenceVersionsTimeline item={open} history={history} />}
    </div>
  );
}
