import { useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { DocumentPicker } from "@/features/tickets/DocumentPicker";
import { RecordPicker, type PickRecord } from "@/features/tickets/RecordPicker";
import { TicketPicker } from "@/features/tickets/TicketPicker";
import {
  artifactOrganize,
  type ArtifactOwnerInput,
} from "@/lib/api/artifact-organize";
import type { ArtifactView } from "@/lib/api/artifacts";
import { client } from "@/lib/api/client";
import { useArtifactWrite } from "../use-artifact-write";
import "./organize.css";
import "../artifact-dialog.css";

type Kind = ArtifactOwnerInput["kind"];
type Chosen = { owner: ArtifactOwnerInput; name: string };

const kinds: { value: Kind; label: string }[] = [
  { value: "ticket", label: "Ticket" },
  { value: "plan", label: "Plan" },
  { value: "document", label: "Document" },
];

function PlanPicker({
  onPick,
}: {
  onPick: (id: string, name: string) => void;
}) {
  return (
    <RecordPicker
      things="Plans"
      placeholder="Search Plans by name"
      search={async (query) => {
        const plans = await client.listPlans();
        const records = plans
          .filter(
            (plan) =>
              !plan.archived &&
              plan.name.toLowerCase().includes(query.toLowerCase()),
          )
          .map((plan): PickRecord & { id: string } => ({
            kind: "plan",
            key: plan.id,
            id: plan.id,
            title: plan.name,
          }));
        return { groups: [{ records }] };
      }}
      onPick={(plan) => onPick(plan.id, plan.title)}
    />
  );
}

/** Link the Artifact to a ticket, Plan or Document. A ticket link adds no Plan link. */
export function LinkDialog({
  view,
  onClose,
}: {
  view: ArtifactView;
  onClose: () => void;
}) {
  const [kind, setKind] = useState<Kind>("ticket");
  const [chosen, setChosen] = useState<Chosen | null>(null);
  const [pinned, setPinned] = useState(false);
  const [busy, setBusy] = useState(false);
  const { write, failure, retry } = useArtifactWrite();
  const done = (saved: boolean) => {
    setBusy(false);
    if (saved) onClose();
  };
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      variant="centered"
      size="sm"
      title="Link to work"
      primaryLabel="Link"
      blockedReason={chosen ? null : ""}
      busy={busy}
      error={
        failure && (
          <FailureAlert
            size="compact"
            failure={failure}
            onRetry={() => void retry().then(done)}
          />
        )
      }
      onSubmit={() => {
        if (!chosen) return;
        setBusy(true);
        void write(() =>
          artifactOrganize.link(
            view.id,
            chosen.owner,
            pinned ? view.version_id : null,
          ),
        ).then(done);
      }}
    >
      <div className="artifact-link-form artifact-modal">
        <SegmentedControl
          aria-label="Kind of record"
          value={kind}
          options={kinds}
          onValueChange={(next) => {
            setKind(next);
            setChosen(null);
          }}
        />
        {kind === "ticket" ? (
          <TicketPicker
            onPick={(ticket) =>
              setChosen({
                owner: { kind, record: ticket.reference },
                name: `${ticket.reference} · ${ticket.title}`,
              })
            }
          />
        ) : kind === "plan" ? (
          <PlanPicker
            onPick={(id, name) =>
              setChosen({ owner: { kind, record: id }, name })
            }
          />
        ) : (
          <DocumentPicker
            onPick={(document) =>
              setChosen({
                owner: { kind, record: document.id },
                name: document.heading,
              })
            }
          />
        )}
        <p className="artifact-dialog-text" role="status">
          {chosen ? `Link to ${chosen.name}` : "Choose a record to link."}
        </p>
        <label className="artifact-link-pin">
          <input
            type="checkbox"
            checked={pinned}
            onChange={(event) => setPinned(event.target.checked)}
          />
          Keep it on v{view.number}
        </label>
      </div>
    </DialogShell>
  );
}
