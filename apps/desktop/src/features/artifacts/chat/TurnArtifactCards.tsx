import { useContext } from "react";
import { useRead } from "@/lib/workspace-reads";
import { ReadsContext } from "@/lib/workspace-reads/reads-context";
import { ChatArtifactCard } from "./ChatArtifactCard";
import { chatArtifactsRead } from "./chat-artifact-reads";
import { loneArtifactVersions } from "./lone-links";

/** Which saves of a Chat belong to one turn, or to one part of a steered turn. */
export type TurnSaves = { turnId: string; after?: string; until?: string };

type Props = {
  chatId: string;
  saves: TurnSaves | undefined;
  /** The final response: a version it pins alone already has its card there. */
  response: string | undefined;
};

function Cards({ chatId, saves, response }: Props & { saves: TurnSaves }) {
  const saved = useRead(chatArtifactsRead, chatId);
  const linked = loneArtifactVersions(response ?? "");
  const at = (time: string) => new Date(time).getTime();
  const cards = (saved.value ?? [])
    .filter(
      (each) =>
        each.turn_id === saves.turnId &&
        (!saves.after || at(each.saved_at) > at(saves.after)) &&
        (!saves.until || at(each.saved_at) <= at(saves.until)) &&
        !linked.has(each.card.version_id),
    )
    .sort((a, b) => at(b.saved_at) - at(a.saved_at));
  const shown = new Set<string>();
  return cards.map(({ card }) => {
    const showCover = !shown.has(card.artifact_id);
    shown.add(card.artifact_id);
    return (
      <ChatArtifactCard
        key={card.version_id}
        card={card}
        showCover={showCover}
      />
    );
  });
}

/** The cards of the versions the Agent saved during a turn. */
export function TurnArtifactCards({ saves, ...props }: Props) {
  const reads = useContext(ReadsContext);
  return reads && saves ? <Cards {...props} saves={saves} /> : null;
}
