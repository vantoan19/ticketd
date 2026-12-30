import { useId } from "react";
import { Layers } from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { useChatRequests } from "@/features/chats/chat-contexts";
import type { View } from "@/lib/api/plans";
import { emptyCopy } from "@/lib/empty-copy-views";
import "./plan-overview-panels.css";

export function PlanEmptyState({
  view,
  onAdd,
  variant = "block",
  onReadSpec,
}: {
  view: View;
  onAdd: () => void;
  variant?: "block" | "overview";
  /** On the Plan's own page the next step is reading the spec it has. */
  onReadSpec?: (() => void) | undefined;
}) {
  const titleId = useId();
  const { requestChat } = useChatRequests();
  const { id, archived, name, spec_document_id } = view.plan;
  const copy = emptyCopy(archived ? "plan-archived" : "plan-start");
  const overview = variant === "overview";
  function planWithAgent() {
    const spec = view.documents.find(
      (document) => document.id === spec_document_id && !document.trashed,
    );
    requestChat({
      kind: "new",
      start: {
        plan: { kind: "plan", id, title: name },
        spec: spec
          ? { kind: "document", id: spec.id, title: spec.heading }
          : null,
        folder: null,
      },
    });
  }
  const actions = !archived && (
    <>
      {onReadSpec ? (
        <Button size="sm" onClick={onReadSpec}>
          Read the spec
        </Button>
      ) : (
        <Button
          variant={overview ? "default" : "outline"}
          size="sm"
          onClick={planWithAgent}
        >
          {overview && (
            <DesktopIcon
              name="MessagesSquare"
              size={14}
              data-icon="inline-start"
            />
          )}
          Plan it with an agent
        </Button>
      )}
      <Button variant="outline" size="sm" onClick={onAdd}>
        {overview && (
          <DesktopIcon name="Plus" size={14} data-icon="inline-start" />
        )}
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
