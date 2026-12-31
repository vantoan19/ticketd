import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Time } from "@/components/ui/time";
import { useChatRequests } from "@/features/chats/use-chats";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { connectorOutcomeLabel } from "@/lib/api/connector-call";
import type { PluginConnector } from "@/lib/api/plugins";
import { useRead } from "@/lib/workspace-reads";
import { connectorActivityRead } from "./connector-reads";
import { connectorToolKindIcons, connectorToolName } from "./connector-tools";

export function RecentConnectorCalls({
  connectorId,
}: {
  connectorId: PluginConnector["id"];
}) {
  const { requestChat } = useChatRequests();
  const {
    value: calls,
    failure,
    retry,
  } = useRead(connectorActivityRead, connectorId);

  return (
    <SettingsSection
      title="Recent activity"
      caption="From the Steps in your Chats and runs, not from what an agent says it did."
    >
      {failure && (
        <FailureAlert failure={failure} size="compact" onRetry={retry} />
      )}
      {!calls && !failure && (
        <p className="plugin-read-message" role="status">
          Loading recent activity…
        </p>
      )}
      {calls?.length === 0 && (
        <p className="plugin-read-message">No recent calls</p>
      )}
      {calls && calls.length > 0 && (
        <SettingsList
          className="connector-calls"
          role="list"
          aria-label="Recent calls"
        >
          {calls.map((call) => {
            const openChat = () =>
              requestChat({
                kind: "open",
                chatId: call.chat_id,
                retention: call.archived ? "archived" : "active",
              });
            return (
              <SettingsRow
                key={call.id}
                className="connector-call-row"
                role="listitem"
                tight
                leading={
                  <DesktopIcon
                    name={connectorToolKindIcons[call.kind]}
                    tone="muted"
                  />
                }
                title={
                  <>
                    {connectorToolName(call.tool)} · {call.summary.target}
                    {call.summary.outcome !== "made" && (
                      <>
                        {" "}
                        <span className="connector-call-outcome">
                          {connectorOutcomeLabel(call.summary.outcome)}
                        </span>
                      </>
                    )}
                  </>
                }
                detail={<Time value={call.started_at} />}
                onOpen={openChat}
                openControl={
                  <button
                    type="button"
                    className="connector-call-chat settings-link"
                    aria-label={`Open Chat ${call.chat_title}`}
                    onClick={openChat}
                  >
                    <DesktopIcon name="MessageSquare" size={14} />
                    <span>{call.chat_title}</span>
                  </button>
                }
              />
            );
          })}
        </SettingsList>
      )}
    </SettingsSection>
  );
}
