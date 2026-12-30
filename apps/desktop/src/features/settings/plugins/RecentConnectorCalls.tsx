import { FailureAlert } from "@/components/ui/failure-alert";
import { useChatRequests } from "@/features/chats/use-chats";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { connectorOutcomeLabel } from "@/lib/api/connector-call";
import type { PluginConnector } from "@/lib/api/plugins";
import { relativeDateTime } from "@/lib/format";
import { useRead } from "@/lib/workspace-reads";
import { connectorActivityRead } from "./connector-reads";

function actionLabel(tool: string) {
  const words = tool.replaceAll("_", " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

export function RecentConnectorCalls({
  connector,
}: {
  connector: PluginConnector;
}) {
  const { requestChat } = useChatRequests();
  const {
    value: calls,
    failure,
    retry,
  } = useRead(connectorActivityRead, connector.id);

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
        <SettingsList role="list" aria-label="Recent calls">
          {calls.map((call) => (
            <SettingsRow
              key={call.id}
              role="listitem"
              title={
                <>
                  {actionLabel(call.tool)} · {call.summary.target}
                  {call.summary.outcome !== "made" &&
                    ` · ${connectorOutcomeLabel(call.summary.outcome)}`}
                </>
              }
              description={call.chat_title}
              detail={
                <time
                  className="connector-call-time block"
                  dateTime={call.started_at}
                >
                  {relativeDateTime(call.started_at)}
                </time>
              }
              onOpen={() =>
                requestChat({
                  kind: "open",
                  chatId: call.chat_id,
                  retention: call.archived ? "archived" : "active",
                })
              }
              openLabel={`Open Chat ${call.chat_title}`}
            />
          ))}
        </SettingsList>
      )}
    </SettingsSection>
  );
}
