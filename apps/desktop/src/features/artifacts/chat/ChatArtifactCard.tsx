import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ArtifactCard } from "@/lib/api/artifacts";
import { useRead } from "@/lib/workspace-reads";
import { ArtifactThumb } from "../ArtifactThumb";
import { artifactVersionsRead } from "../artifact-reads";
import { kindLabel, typeIcons } from "../artifact-words";
import { DesignCard } from "../design-picture/DesignCard";
import { tellApart } from "../history/history-words";
import { followNewest } from "../last-place";
import { useOpenArtifact } from "./artifact-open";
import "../artifacts.css";
import "./chat-artifacts.css";

/**
 * One saved version in the conversation. It stays on that version, and the
 * newest one follows whatever is saved after it.
 */
export function ChatArtifactCard({
  card,
  showCover = true,
}: {
  card: ArtifactCard;
  showCover?: boolean;
}) {
  const open = useOpenArtifact();
  const versions = useRead(artifactVersionsRead, card.artifact_id);
  const version = versions.value?.find((each) => each.id === card.version_id);
  const apart = version && tellApart(version, versions.value!);
  const kind = kindLabel(card.artifact_type, card.primary_filename);
  const facts = [
    `${kind} · v${card.number}`,
    apart,
    card.released && "Contents removed",
    card.incomplete && "Incomplete",
  ].filter(Boolean);
  const label = [
    card.released
      ? `Open current version of ${card.title}`
      : `Open ${card.title}`,
    ...facts,
  ].join(", ");
  const show = () => {
    // Removed contents have nothing to show; current does.
    const current =
      card.released || card.version_id === card.current_version_id;
    // Asked for by name, so an older version left open gives way.
    if (current) followNewest(card.artifact_id);
    open({
      id: card.artifact_id,
      version: current ? null : card.version_id,
      title: card.title,
    });
  };
  if (card.artifact_type === "design" && showCover && !card.released)
    return (
      <DesignCard
        artifactId={card.artifact_id}
        versionId={card.version_id}
        title={card.title}
        facts={[`v${card.number}`, apart, card.incomplete && "Incomplete"]}
        label={label}
        onOpen={show}
      />
    );
  const picture = (
    <ArtifactThumb
      type={card.artifact_type}
      thumbnail={card.released ? null : card.thumbnail}
      primary={card.primary_filename}
      version={
        card.released
          ? undefined
          : {
              artifactId: card.artifact_id,
              versionId: card.version_id,
              member: card.primary,
            }
      }
    />
  );
  return (
    <button
      type="button"
      className="chat-artifact-card"
      aria-label={label}
      onClick={show}
    >
      {showCover && <span className="chat-artifact-cover">{picture}</span>}
      <span className="chat-artifact-line">
        <DesktopIcon name={typeIcons[card.artifact_type]} />
        <span className="chat-artifact-name truncate">{card.title}</span>
        <span className="chat-artifact-facts truncate">
          {facts.join(" · ")}
        </span>
        <DesktopIcon name="ArrowUpRight" />
      </span>
    </button>
  );
}
