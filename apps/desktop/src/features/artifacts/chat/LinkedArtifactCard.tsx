import { useContext, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useRead, skip } from "@/lib/workspace-reads";
import { ReadsContext } from "@/lib/workspace-reads/reads-context";
import { ChatArtifactCard } from "./ChatArtifactCard";
import { artifactCardRead, artifactLinkRead } from "./chat-artifact-reads";
import "./chat-artifacts.css";

type Props = {
  uri: string;
  /** The link as it reads where no card can stand. */
  children: ReactNode;
};

function Linked({ uri, children }: Props) {
  const link = useRead(artifactLinkRead, uri);
  const resolution = link.value?.resolution;
  const pinned = resolution?.pinned_version_id;
  const card = useRead(
    artifactCardRead,
    resolution && pinned
      ? { id: resolution.artifact_id, version: pinned }
      : skip,
  );
  if (card.value) return <ChatArtifactCard card={card.value} />;
  // A pinned version this computer does not have says so.
  if (pinned && card.value === null)
    return (
      <div className="chat-artifact-gone">
        <DesktopIcon name="Box" />
        <span>This version is not on this computer yet</span>
        <Button variant="ghost" size="sm" onClick={() => void card.retry()}>
          Retry
        </Button>
      </div>
    );
  return children;
}

/** A pinned Artifact link standing alone in a message, as its card. */
export function LinkedArtifactCard(props: Props) {
  return useContext(ReadsContext) ? <Linked {...props} /> : props.children;
}
