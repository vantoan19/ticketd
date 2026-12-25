/**
 * Opening the record a discussion is on, at that discussion. Every source kind is listed
 * here, so a new one cannot be added without saying where it leads.
 */
import { useContext, useState, type ReactNode } from "react";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import {
  ArtifactOpener,
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import type { DiscussionSource } from "@/lib/api/discussions";
import { returnToDiscussion } from "./return-to";
import { recordOf } from "./surface";

type Kind = DiscussionSource["kind"];

export const SOURCE_WORDS: Record<Kind, { name: string; back: string }> = {
  document: { name: "Document", back: "Back to the passage" },
  ticket: { name: "Ticket", back: "Back to the passage" },
  ticket_update: { name: "Ticket", back: "Back to the passage" },
  attachment: { name: "File", back: "Back to the File" },
  plan: { name: "Plan", back: "Back to the Plan" },
  artifact: { name: "Artifact", back: "Back to the Artifact" },
};

export function useOpenSource(
  openTicket: ((reference: string) => void) | null | undefined,
): {
  /** False where the record cannot be opened from. */
  canOpen: (kind: Kind, ticket: string | null) => boolean;
  /** `ticket` is the reference of a Ticket source, which opens by reference. */
  open: (
    source: DiscussionSource,
    discussionId: string,
    ticket: string | null,
  ) => void;
  /** Rendered beside the control: a File opens over the screen it was asked from. */
  viewer: ReactNode;
} {
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const openArtifact = useContext(ArtifactOpener);
  const [viewing, setViewing] = useState<string | null>(null);
  const opener = (kind: Kind, ticket: string | null) => {
    switch (kind) {
      case "document":
        return openDocument && ((id: string) => openDocument(id));
      case "plan":
        return openPlan && ((id: string) => openPlan(id));
      case "attachment":
        return setViewing;
      case "artifact":
        return openArtifact;
      case "ticket":
      case "ticket_update":
        return ticket && openTicket ? () => openTicket(ticket) : null;
    }
  };
  return {
    canOpen: (kind, ticket) => Boolean(opener(kind, ticket)),
    open: (source, discussionId, ticket) => {
      returnToDiscussion({ sourceId: recordOf(source), discussionId });
      opener(source.kind, ticket)?.(source.id);
    },
    viewer: viewing && (
      <AttachmentPreview
        target={{ id: viewing }}
        onClose={() => setViewing(null)}
      />
    ),
  };
}
