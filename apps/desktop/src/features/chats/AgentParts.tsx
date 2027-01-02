/** How a saved Agent is named on the messages of a Chat. */
import { SOURCE_WORDS } from "@/features/discussions/open-source";
import { useAskedPlace } from "@/features/chats/use-agent-records";
import { Tooltip } from "@/components/ui/tooltip";
import type { ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AgentFace } from "@/features/agents/AgentFace";
import {
  useAgentChat,
  useAgentProfile,
} from "@/features/chats/agent-chat-context";
import type { MessageReference } from "@/lib/api/bindings/MessageReference";
import "./agent-chat.css";

/** Face, name and handle over an Agent's answer, with the turn's time at the end. */
export function AgentAuthor({
  agent,
  time,
  ranOn,
}: {
  agent: { id: string; name: string };
  time?: ReactNode;
  /** Named once a Chat has changed hands. */
  ranOn?: string | undefined;
}) {
  const profile = useAgentProfile(agent);
  return (
    <div className="agent-author">
      <AgentFace agent={profile} size={20} />
      <Tooltip content={profile.name} overflowOnly>
        <strong>{profile.name}</strong>
      </Tooltip>
      {(profile.handle || ranOn) && (
        <small>
          {[profile.handle && `@${profile.handle}`, ranOn]
            .filter(Boolean)
            .join(" · ")}
        </small>
      )}
      {time}
    </div>
  );
}

/** "To @reviewer", inside the person's own message. */
export function MessageRecipient({
  agent,
}: {
  agent: { id: string; name: string };
}) {
  const profile = useAgentProfile(agent);
  return (
    <span className="chat-asked">
      To {profile.handle ? `@${profile.handle}` : profile.name}
    </span>
  );
}

/** What one message supplied to the Agent it was for, folded. */
export function MessageReferenceList({ messageId }: { messageId: string }) {
  const { agents, references, discussionId } = useAgentChat();
  const place = useAskedPlace(discussionId);
  const sent = references?.get(messageId);
  if (!sent?.items.length) return null;
  const name = agents?.get(sent.agent_id)?.name ?? "The Agent";
  const source = sent.items.filter((item) => item.kind === "task_context");
  // The person can send a message without the passage.
  const passageSent = source.some((item) =>
    item.section_id.endsWith(":passage"),
  );
  const line = (item: MessageReference) =>
    item.kind === "memory"
      ? {
          label: "Saved memory",
          words: item.memory ?? "Changed since it was sent",
        }
      : {
          label: "Instructions",
          words: `From ${name}`,
        };
  return (
    <details className="agent-references">
      <summary>
        <DesktopIcon name="Paperclip" size={14} />
        <span>Message references</span>
        <DesktopIcon name="ChevronDown" size={14} />
      </summary>
      {source.length > 0 &&
        (place?.passage && passageSent ? (
          <div>
            <strong>
              {place.title ??
                place.ticket_reference ??
                SOURCE_WORDS[place.source.kind].name}
            </strong>{" "}
            · “{place.passage}”
          </div>
        ) : (
          <div>
            <strong>From the source</strong> · {source.length}{" "}
            {source.length === 1 ? "part" : "parts"}
          </div>
        ))}
      {sent.items
        .filter((item) => item.kind !== "task_context")
        .map((item) => (
          <div key={item.section_id}>
            <strong>{line(item).label}</strong> · {line(item).words}
          </div>
        ))}
    </details>
  );
}
