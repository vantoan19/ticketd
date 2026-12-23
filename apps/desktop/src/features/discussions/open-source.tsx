/**
 * Opening the record a discussion is on, at that discussion. Every source kind is listed
 * here, so a new one cannot be added without saying where it leads.
 */
import { useContext, useState, type ReactNode } from "react";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import type { ChatSource } from "@/lib/api/agent-requests";
import { returnToDiscussion } from "./return-to";

type Source = ChatSource["source"];

export const SOURCE_WORDS: Record<
  Source["kind"],
  { name: string; back: string }
> = {
  document: { name: "Document", back: "Back to the passage" },
  attachment: { name: "File", back: "Back to the File" },
  plan: { name: "Plan", back: "Back to the Plan" },
};

export function useOpenSource(): {
  /** False where the record cannot be opened from. */
  canOpen: (kind: Source["kind"]) => boolean;
  open: (source: Source, discussionId: string) => void;
  /** Rendered beside the control: a File opens over the screen it was asked from. */
  viewer: ReactNode;
} {
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const [viewing, setViewing] = useState<string | null>(null);
  const opener = (kind: Source["kind"]) => {
    switch (kind) {
      case "document":
        return openDocument;
      case "plan":
        return openPlan;
      case "attachment":
        return setViewing;
    }
  };
  return {
    canOpen: (kind) => Boolean(opener(kind)),
    open: ({ kind, id }, discussionId) => {
      returnToDiscussion({ sourceId: id, discussionId });
      opener(kind)?.(id);
    },
    viewer: viewing && (
      <AttachmentPreview
        target={{ id: viewing }}
        onClose={() => setViewing(null)}
      />
    ),
  };
}
