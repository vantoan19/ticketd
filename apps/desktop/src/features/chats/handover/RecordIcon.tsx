import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ChatState } from "@/features/chats/client";
import { StatusIcon } from "@/features/tickets/StatusIcon";

const RECORD_ICON = {
  project: "Folder",
  ticket: "Ticket",
  plan: "Layers",
  document: "FileText",
} as const;

/** A record as the Chat knows it: a ticket keeps its status mark. */
export function RecordIcon({
  kind,
  id,
  links,
}: {
  kind: keyof typeof RECORD_ICON;
  id: string;
  links: ChatState["links"];
}) {
  const link = links.find((each) => each.id === id);
  return link?.kind === "ticket" ? (
    <StatusIcon
      status={link.status}
      own={link.project_status}
      size={14}
      decorative
    />
  ) : (
    <DesktopIcon name={RECORD_ICON[kind]} size={14} />
  );
}
