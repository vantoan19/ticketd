import { useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { useChatFeature } from "@/features/chats/use-chats";
import { artifactOrganize } from "@/lib/api/artifact-organize";
import type { ArtifactView } from "@/lib/api/artifacts";
import type { ArtifactLinkTargets } from "../ArtifactDetails";
import { useArtifactWrite } from "../use-artifact-write";
import { LinkDialog } from "./LinkDialog";
import "./organize.css";

const linkIcons = {
  ticket: "CircleDot",
  plan: "Layers",
  document: "FileText",
} as const;

/** The records the Artifact is linked from, in its details. */
export function LinkedWork({
  view,
  links,
}: {
  view: ArtifactView;
  links: ArtifactLinkTargets;
}) {
  const [linking, setLinking] = useState(false);
  const { requestChat } = useChatFeature();
  const origin = view.chat;
  const { write, failure, retry } = useArtifactWrite();
  return (
    <>
      {origin && (
        <div className="artifact-link">
          <button
            type="button"
            className="artifact-row"
            onClick={() =>
              requestChat({
                kind: "open",
                chatId: origin.chat_id,
                retention: "active",
              })
            }
          >
            <DesktopIcon name="MessagesSquare" />
            <span className="artifact-row-name">{origin.title ?? "Chat"}</span>
            <span className="artifact-row-end">Origin</span>
          </button>
        </div>
      )}
      {view.links.map((link) => (
        <div
          key={`${link.kind} ${link.record} ${link.pinned?.version_id ?? ""}`}
          className="artifact-link"
          data-removable={link.removable || undefined}
        >
          <button
            type="button"
            className="artifact-row"
            onClick={() => links[link.kind](link.record)}
          >
            <DesktopIcon name={linkIcons[link.kind]} />
            <span className="artifact-row-name">{link.label}</span>
            {link.pinned && (
              <span className="artifact-row-end">v{link.pinned.number}</span>
            )}
            <DesktopIcon name="ArrowUpRight" size={14} />
          </button>
          {link.removable && (
            <IconButton
              label={`Remove link to ${link.label}`}
              size="icon-card"
              onClick={() =>
                void write(() =>
                  artifactOrganize.unlink(
                    view.id,
                    { kind: link.kind, record: link.record },
                    link.pinned?.version_id ?? "",
                  ),
                )
              }
            >
              <DesktopIcon name="X" />
            </IconButton>
          )}
        </div>
      ))}
      {view.links.length === 0 && !origin && (
        <p className="artifact-none">No ticket or Plan linked</p>
      )}
      {failure && (
        <FailureAlert
          size="compact"
          failure={failure}
          onRetry={() => void retry()}
        />
      )}
      <button
        type="button"
        className="artifact-row"
        onClick={() => setLinking(true)}
      >
        <DesktopIcon name="Plus" />
        <span className="artifact-row-name">Link to work</span>
      </button>
      {linking && <LinkDialog view={view} onClose={() => setLinking(false)} />}
    </>
  );
}
