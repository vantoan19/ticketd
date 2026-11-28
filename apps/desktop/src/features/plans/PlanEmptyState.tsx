import { useId } from "react";
import { Layers, MessagesSquare, Plus } from "lucide-react";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { useChatFeature } from "@/features/chats/use-chats";
import type { View } from "@/lib/api/plans";
import { emptyCopy } from "@/lib/empty-copy";
import "./plan-overview-panels.css";

export function PlanEmptyState({
  view,
  onAdd,
  variant = "block",
}: {
  view: View;
  onAdd: () => void;
  variant?: "block" | "overview";
}) {
  const titleId = useId();
  const { enabled, requestChat } = useChatFeature();
  const { archived, name, spec_document_id } = view.plan;
  const copy = emptyCopy(archived ? "plan-archived" : "plan-start");
  const overview = variant === "overview";
  function planWithAgent() {
    const spec = view.documents.find(
      (document) => document.id === spec_document_id && !document.trashed,
    );
    requestChat({
      kind: "new",
      start: {
        planName: name,
        spec: spec
          ? { kind: "document", id: spec.id, title: spec.heading }
          : null,
        folder: null,
      },
    });
  }
  const actions = !archived && (
    <>
      {enabled && (
        <Button
          variant={overview ? "default" : "outline"}
          size="sm"
          onClick={planWithAgent}
        >
          {overview && (
            <MessagesSquare data-icon="inline-start" aria-hidden="true" />
          )}
          Plan it with an agent
        </Button>
      )}
      <Button variant="outline" size="sm" onClick={onAdd}>
        {overview && <Plus data-icon="inline-start" aria-hidden="true" />}
        {copy.action}
      </Button>
    </>
  );
  if (overview) {
    return (
      <div className="plan-overview-callout plan-overview-empty">
        <Alert presentation="callout" role="region" aria-labelledby={titleId}>
          <AlertTitle level={2} id={titleId}>
            {copy.title}
          </AlertTitle>
          <AlertDescription>{copy.sentence}</AlertDescription>
          {actions && <AlertActions>{actions}</AlertActions>}
        </Alert>
      </div>
    );
  }
  return (
    <EmptyState
      icon={<Layers />}
      title={copy.title}
      description={copy.sentence}
      action={actions}
    />
  );
}
