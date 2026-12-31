import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Switch } from "@/components/ui/switch";
import { read, updateRead, useRead, useWrote } from "@/lib/workspace-reads";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  automationsClient,
  type AutomationConnector,
  type AutomationConnectorToolKey,
} from "./client";

function connected(connector: AutomationConnector): boolean {
  return (
    connector.status === "connected" || connector.status === "session_only"
  );
}

function statusText(connector: AutomationConnector): string {
  switch (connector.status) {
    case "disconnected":
      return "Connect in Settings → Plugins";
    case "sign_in_again":
      return "Sign-in ended";
    case "keychain_locked":
      return "Keychain locked";
    case "unavailable":
      return "Unavailable on this computer";
    case "connected":
    case "session_only":
      return connector.allowed_here
        ? "Reading is on"
        : "Not allowed on this computer";
  }
}

const agentConnectorsRead = read({
  key: "automation-agent-connectors",
  call: automationsClient.agentConnectors,
  failure: "load the agent’s connectors",
});

export function AgentConnectors({ agentId }: { agentId: string }) {
  const {
    value: connectors,
    failure: loadFailure,
    retry,
  } = useRead(agentConnectorsRead, agentId);
  const wrote = useWrote();
  const [saveFailure, setSaveFailure] = useState<FailureDescription | null>(
    null,
  );
  const [busy, setBusy] = useState(false);

  async function choose(
    connector: string,
    enabled: boolean,
    tool?: AutomationConnectorToolKey | string,
    hereOnly = false,
  ) {
    setBusy(true);
    setSaveFailure(null);
    try {
      const next = await automationsClient.chooseAgentConnector(
        agentId,
        connector,
        enabled,
        tool,
        hereOnly,
      );
      await wrote({
        fills: [
          // Keep an answer already refreshed while the write was in flight.
          updateRead(agentConnectorsRead, agentId, (current) =>
            current === connectors ? next : current,
          ),
        ],
      });
    } catch (reason) {
      setSaveFailure(describeFailure(reason, "save the connector choice"));
    } finally {
      setBusy(false);
    }
  }

  const selected = connectors?.filter((connector) => connector.selected) ?? [];
  const available =
    connectors?.filter(
      (connector) => !connector.selected && connected(connector),
    ) ?? [];
  const onlyAvailable = available.length === 1 ? available[0] : undefined;
  const usable = selected.filter(
    (connector) => connector.allowed_here && connected(connector),
  );
  const names = new Intl.ListFormat("en").format(
    usable.map(({ name }) => name),
  );
  const mutationCount = usable.reduce(
    (total, connector) =>
      total +
      connector.tools.filter(({ enabled, blocked }) => enabled && !blocked)
        .length,
    0,
  );
  return (
    <section
      className="auto-agent-field auto-agent-connectors"
      aria-label="Connectors"
    >
      <div className="auto-agent-connector-header">
        <div className="auto-agent-connector-summary">
          <span className="auto-agent-label">Connectors</span>
          <p className="auto-agent-hint">
            {!connectors
              ? "Connector choices sync with the agent. Allow them on each computer."
              : usable.length === 0
                ? "This agent has no connector access."
                : `This agent has access to ${names} on this computer${mutationCount === 0 ? " for reading only." : ", with changes limited to the tools turned on below."}`}
          </p>
        </div>
        {onlyAvailable ? (
          <Button
            variant="ghost"
            size="compact-wrap"
            disabled={busy}
            onClick={() => void choose(onlyAvailable.id, true)}
          >
            <DesktopIcon name="Plus" data-icon="inline-start" />
            Add {onlyAvailable.name}
          </Button>
        ) : available.length > 1 ? (
          <Select
            value=""
            onValueChange={(id) => void choose(id, true)}
            disabled={busy}
          >
            <SelectTrigger aria-label="Add connector" size="compact">
              <SelectValue placeholder="Add connector" />
            </SelectTrigger>
            <SelectContent>
              {available.map(({ id, name }) => (
                <SelectItem key={id} value={id}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ) : null}
      </div>
      {loadFailure && (
        <FailureAlert size="compact" failure={loadFailure} onRetry={retry} />
      )}
      {saveFailure && <FailureAlert size="compact" failure={saveFailure} />}
      {connectors && available.length === 0 && selected.length === 0 && (
        <p className="auto-agent-hint">
          Connect a service in Settings → Plugins to add it here.
        </p>
      )}
      {selected.length > 0 && (
        <SettingsList footerTone="recessed">
          {selected.map((connector) => (
            <div
              key={connector.id}
              className="auto-agent-connector-group"
              role="group"
              aria-label={connector.name}
            >
              <SettingsRow
                title={
                  <span className="auto-agent-connector-name">
                    <ConnectorMark id={connector.id} />
                    <span>{connector.name}</span>
                  </span>
                }
                description={statusText(connector)}
                trailing={
                  <div className="flex flex-wrap items-center gap-2">
                    {!connector.allowed_here && connected(connector) && (
                      <Button
                        variant="outline"
                        size="compact"
                        disabled={busy}
                        aria-label={`Allow here for ${connector.name} reads`}
                        onClick={() =>
                          void choose(connector.id, true, undefined, true)
                        }
                      >
                        Allow here
                      </Button>
                    )}
                    <Button
                      variant="ghost"
                      size="compact"
                      aria-label={`Remove ${connector.name}`}
                      disabled={busy}
                      onClick={() => void choose(connector.id, false)}
                    >
                      Remove
                    </Button>
                  </div>
                }
              />
              {connector.tools
                .filter(({ kind }) => kind !== "read")
                .map((tool) => (
                  <SettingsRow
                    key={tool.tool}
                    title={tool.description}
                    description={[
                      tool.blocked && "Blocked in Settings → Plugins.",
                      tool.enabled
                        ? !tool.blocked &&
                          connected(connector) &&
                          connector.allowed_here
                          ? "Runs without asking."
                          : "Enabled for this Automation."
                        : tool.requested
                          ? "Not allowed on this computer."
                          : !tool.blocked && "Blocked.",
                      !tool.can_read_back &&
                        "ticketd can’t check what is there first.",
                    ]
                      .filter(Boolean)
                      .join(" ")}
                    trailing={
                      tool.requested && !tool.enabled ? (
                        <div className="flex flex-wrap items-center gap-2">
                          <Button
                            variant="outline"
                            size="compact"
                            aria-label={`Allow here for ${tool.description}`}
                            disabled={
                              busy ||
                              tool.blocked ||
                              !connector.allowed_here ||
                              !connected(connector)
                            }
                            onClick={() =>
                              void choose(connector.id, true, tool, true)
                            }
                          >
                            Allow here
                          </Button>
                          <Button
                            variant="ghost"
                            size="compact"
                            aria-label={`Turn off ${tool.description}`}
                            disabled={busy}
                            onClick={() =>
                              void choose(connector.id, false, tool)
                            }
                          >
                            Turn off
                          </Button>
                        </div>
                      ) : (
                        <Switch
                          size="compact"
                          aria-label={tool.description}
                          checked={tool.enabled}
                          disabled={
                            busy ||
                            (!tool.enabled &&
                              (tool.blocked ||
                                !connector.allowed_here ||
                                !connected(connector)))
                          }
                          onCheckedChange={(enabled) =>
                            void choose(connector.id, enabled, tool)
                          }
                        />
                      )
                    }
                  />
                ))}
              {connector.unavailable_tools.map((tool) => (
                <SettingsRow
                  key={tool}
                  title={<code className="font-mono font-normal">{tool}</code>}
                  description="Unavailable on this computer"
                  trailing={
                    <Button
                      variant="ghost"
                      size="compact"
                      aria-label={`Turn off ${tool}`}
                      disabled={busy}
                      onClick={() => void choose(connector.id, false, tool)}
                    >
                      Turn off
                    </Button>
                  }
                />
              ))}
            </div>
          ))}
          <SettingsListFooter>
            Anything off is blocked. A step that needs it fails without asking.
          </SettingsListFooter>
        </SettingsList>
      )}
    </section>
  );
}
