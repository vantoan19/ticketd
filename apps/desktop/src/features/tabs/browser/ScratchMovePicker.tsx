import { useChatClient } from "@/features/chats/client";
import { RecordPicker, type PickRecord } from "@/features/tickets/RecordPicker";
import { searchMatch } from "@/lib/search-match";
import { useWorkspaceChange } from "@/lib/workspace-change";
import "./scratch-move.css";

export type ScratchMoveTarget =
  | { kind: "chat"; id: string }
  | { kind: "ticket"; reference: string }
  | { kind: "plan"; id: string };

/** Chats listed before anything is typed, so tickets and Plans stay in view. */
const RECENT_CHATS = 3;

export function ScratchMovePicker({
  onPick,
}: {
  onPick: (target: ScratchMoveTarget) => void;
}) {
  const chatClient = useChatClient();
  const revision = useWorkspaceChange();
  return (
    <RecordPicker
      things="Chats, tickets and Plans"
      placeholder="Search by title or reference"
      revision={revision}
      search={async (query) => {
        const [chats, records] = await Promise.all([
          chatClient.listChats("active"),
          chatClient.searchRecords(query),
        ]);
        const found: (PickRecord & { target: ScratchMoveTarget })[] = [];
        const matching = chats.filter(
          (item) => !query || searchMatch(item.title, query) !== null,
        );
        for (const item of query
          ? matching
          : matching.slice(0, RECENT_CHATS)) {
          found.push({
            kind: "chat",
            key: `chat:${item.id}`,
            title: item.title,
            target: { kind: "chat", id: item.id },
          });
        }
        for (const record of records) {
          if (record.kind === "ticket") {
            found.push({
              kind: "ticket",
              key: `ticket:${record.id}`,
              reference: record.reference,
              title: record.title,
              status: record.status,
              project_status: record.project_status,
              target: { kind: "ticket", reference: record.reference },
            });
          } else if (record.kind === "plan") {
            found.push({
              kind: "plan",
              key: `plan:${record.id}`,
              title: record.title,
              target: { kind: "plan", id: record.id },
            });
          }
        }
        return {
          groups: [{ ...(!query && { heading: "Recent" }), records: found }],
        };
      }}
      onPick={({ target }) => onPick(target)}
      empty={(query) =>
        query
          ? `No Chat, ticket or Plan matches “${query}”`
          : "No Chats, tickets or Plans yet"
      }
    />
  );
}
