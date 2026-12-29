import { useEffect, useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useChatRequests } from "@/features/chats/use-chats";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { connectorOutcomeLabel } from "@/lib/api/connector-call";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  pluginsClient,
  type PluginConnector,
  type RecentConnectorCall,
} from "@/lib/api/plugins";
import { relativeDateTime } from "@/lib/format";

type Activity =
  | { calls: RecentConnectorCall[] }
  | { failure: ReturnType<typeof describeFailure> };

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
  const [activity, setActivity] = useState<Activity>();
  const [attempt, setAttempt] = useState(0);
  const { id, last_used_at: lastUsedAt } = connector;

  useEffect(() => {
    if (!lastUsedAt) return;
    let current = true;
    void pluginsClient.recentCalls(id).then(
      (calls) => {
        if (current) setActivity({ calls });
      },
      (reason: unknown) => {
        if (current) {
          setActivity({
            failure: describeFailure(reason, "load recent activity"),
          });
        }
      },
    );
    return () => {
      current = false;
    };
  }, [id, lastUsedAt, attempt]);

  return (
    <SettingsSection
      title="Recent activity"
      caption="From the Steps in your Chats and runs, not from what an agent says it did."
    >
      {!lastUsedAt ||
      (activity && "calls" in activity && !activity.calls.length) ? (
        <p className="text-sm text-muted-foreground">No recent calls</p>
      ) : !activity ? (
        <p className="text-sm text-muted-foreground" role="status">
          Loading recent activity…
        </p>
      ) : "failure" in activity ? (
        <FailureAlert
          failure={activity.failure}
          size="compact"
          onRetry={() => {
            setActivity(undefined);
            setAttempt((previous) => previous + 1);
          }}
        />
      ) : (
        <SettingsList role="list" aria-label="Recent calls">
          {activity.calls.map((call) => (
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
                <time dateTime={call.started_at}>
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
