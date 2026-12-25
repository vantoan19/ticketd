import { useContext } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ChatArtifact } from "@/lib/api/artifacts";
import { useRead } from "@/lib/workspace-reads";
import { ReadsContext } from "@/lib/workspace-reads/reads-context";
import { typeIcons } from "../artifact-words";
import { useOpenArtifact } from "./artifact-open";
import { chatArtifactsRead } from "./chat-artifact-reads";

/** The latest save of each Artifact, the most recently saved first. */
function latest(saved: ChatArtifact[]) {
  const byArtifact = new Map<string, ChatArtifact>();
  for (const each of saved) {
    byArtifact.delete(each.card.artifact_id);
    byArtifact.set(each.card.artifact_id, each);
  }
  return [...byArtifact.values()].reverse().map((each) => each.card);
}

function Section({ chatId }: { chatId: string }) {
  const saved = useRead(chatArtifactsRead, chatId);
  const open = useOpenArtifact();
  const cards = latest(saved.value ?? []);
  if (!cards.length) return null;
  return (
    <section className="rail-section" aria-label="Artifacts">
      <h3 className="rail-section-head">Artifacts</h3>
      <ul className="rail-list">
        {cards.map((card) => (
          <li key={card.artifact_id}>
            <button
              type="button"
              className="rail-row"
              onClick={() =>
                open({
                  id: card.artifact_id,
                  version: card.released ? null : card.version_id,
                  title: card.title,
                })
              }
            >
              <span className="rail-row-icon" aria-hidden="true">
                <DesktopIcon name={typeIcons[card.artifact_type]} />
              </span>
              <span className="rail-row-label truncate">{card.title}</span>
              <span className="rail-row-meta">v{card.number}</span>
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** The Artifacts part of a Chat's Details. */
export function ChatSavedArtifacts({ chatId }: { chatId: string }) {
  return useContext(ReadsContext) ? <Section chatId={chatId} /> : null;
}
