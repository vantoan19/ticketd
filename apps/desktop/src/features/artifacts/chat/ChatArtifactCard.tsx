import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ArtifactCard } from "@/lib/api/artifacts";
import { useRead } from "@/lib/workspace-reads";
import { ArtifactThumb } from "../ArtifactThumb";
import { artifactVersionsRead } from "../artifact-reads";
import { kindLabel, typeIcons } from "../artifact-words";
import { tellApart } from "../history/history-words";
import { useOpenArtifact } from "./artifact-open";
import { DesignCardCover } from "./DesignCardCover";
import "../artifacts.css";
import "./chat-artifacts.css";

/** One saved version in the conversation. It stays on that version. */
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
  const picture = (
    <ArtifactThumb
      type={card.artifact_type}
      thumbnail={card.released ? null : card.thumbnail}
      primary={card.primary_filename}
      deck={{
        artifactId: card.artifact_id,
        versionId: card.version_id,
        member: card.primary,
      }}
    />
  );
  return (
    <button
      type="button"
      className="chat-artifact-card"
      aria-label={[
        card.released
          ? `Open current version of ${card.title}`
          : `Open ${card.title}`,
        ...facts,
      ].join(", ")}
      onClick={() =>
        open({
          id: card.artifact_id,
          // Removed contents have nothing to show; current does.
          version: card.released ? null : card.version_id,
          title: card.title,
        })
      }
    >
      {showCover &&
        (card.artifact_type === "design" && !card.released ? (
          <DesignCardCover
            artifactId={card.artifact_id}
            versionId={card.version_id}
            fallback={picture}
          />
        ) : (
          <span
            className="chat-artifact-cover"
            data-design={card.artifact_type === "design" || undefined}
          >
            {picture}
          </span>
        ))}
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
