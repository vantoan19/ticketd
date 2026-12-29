import { useCallback, useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Switch } from "@/components/ui/switch";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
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
      return "Reading is on";
  }
}

export function AgentConnectors({ agentId }: { agentId: string }) {
  const [connectors, setConnectors] = useState<AutomationConnector[]>();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [reload, setReload] = useState(0);
  const readFailed = useCallback((reason: unknown) => {
    setFailure(describeFailure(reason, "load the agent’s connectors"));
  }, []);
  useEffect(() => {
    let current = true;
    void automationsClient.agentConnectors(agentId).then(
      (next) => {
        if (current) setConnectors(next);
      },
      (reason: unknown) => {
        if (current) readFailed(reason);
      },
    );
    return () => {
      current = false;
    };
  }, [agentId, readFailed, reload]);

  async function choose(
    connector: string,
    enabled: boolean,
    tool?: AutomationConnectorToolKey,
  ) {
    setBusy(true);
    setFailure(null);
    try {
      setConnectors(
        await automationsClient.chooseAgentConnector(
          agentId,
          connector,
          enabled,
          tool,
        ),
      );
    } catch (reason) {
      setFailure(describeFailure(reason, "save the connector choice"));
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
  const usable = selected.filter(connected);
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
    <section className="auto-agent-field" aria-label="Connectors">
      <span className="auto-agent-label">Connectors</span>
      {failure && (
        <FailureAlert
          size="compact"
          failure={failure}
          onRetry={() => {
            setFailure(null);
            setReload((version) => version + 1);
          }}
        />
      )}
      <p className="auto-agent-hint">
        {!connectors
          ? "Connector choices apply to this Automation agent on this computer."
          : usable.length === 0
            ? "This agent has no connector access."
            : `This agent has access to ${names} on this computer${mutationCount === 0 ? " for reading only." : ", with changes limited to the tools turned on below."}`}
      </p>
      {onlyAvailable ? (
        <Button
          variant="outline"
          size="compact"
          disabled={busy}
          onClick={() => void choose(onlyAvailable.id, true)}
        >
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
      ) : connectors && selected.length === 0 ? (
        <p className="auto-agent-hint">
          Connect a service in Settings → Plugins to add it here.
        </p>
      ) : null}
      {selected.map((connector) => (
        <SettingsList key={connector.id} aria-label={connector.name}>
          <SettingsRow
            title={connector.name}
            description={statusText(connector)}
            trailing={
              <Button
                variant="ghost"
                size="sm"
                aria-label={`Remove ${connector.name}`}
                disabled={busy}
                onClick={() => void choose(connector.id, false)}
              >
                Remove
              </Button>
            }
          />
          {connector.tools
            .filter(({ kind }) => kind !== "read")
            .map((tool) => (
              <SettingsRow
                key={tool.tool}
                title={tool.description}
                description={[
                  tool.blocked
                    ? "Blocked in Settings → Plugins."
                    : tool.enabled
                      ? "Runs without asking."
                      : "Blocked.",
                  !tool.can_read_back &&
                    "ticketd can’t check what is there first.",
                ]
                  .filter(Boolean)
                  .join(" ")}
                trailing={
                  <Switch
                    size="compact"
                    aria-label={tool.description}
                    checked={tool.enabled && !tool.blocked}
                    disabled={busy || tool.blocked || !connected(connector)}
                    onCheckedChange={(enabled) =>
                      void choose(connector.id, enabled, tool)
                    }
                  />
                }
              />
            ))}
        </SettingsList>
      ))}
    </section>
  );
}
