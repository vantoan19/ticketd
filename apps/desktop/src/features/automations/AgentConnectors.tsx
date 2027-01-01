import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Expand } from "@/components/ui/motion";
import { StatusLabel } from "@/components/ui/status-label";
import { Switch } from "@/components/ui/switch";
import { read, updateRead, useRead, useWrote } from "@/lib/workspace-reads";
import {
  SettingsList,
  SettingsListFooter,
} from "@/features/settings/layout/SettingsList";
import { connectorToolName } from "@/features/settings/plugins/connector-tools";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";
import {
  ConnectorLogosContext,
  useInstalledConnectorLogos,
} from "@/features/settings/plugins/connector-logos";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  automationsClient,
  type AutomationConnector,
  type AutomationConnectorToolKey,
} from "./client";

type Tool = AutomationConnector["tools"][number];

const and = new Intl.ListFormat("en");
const lower = (text: string) =>
  /^[A-Z][a-z]*\b/.test(text) ? text[0]!.toLowerCase() + text.slice(1) : text;

function isConnected(connector: AutomationConnector): boolean {
  return (
    connector.status === "connected" || connector.status === "session_only"
  );
}

/** A plugin can describe a tool in a paragraph; its name then says it shorter. */
function toolTitle(tool: Tool): string {
  const description = tool.description.trim().replace(/\.$/, "");
  return description && description.length <= 32
    ? description
    : connectorToolName(tool.tool);
}

const readTools = ({ tools }: AutomationConnector) =>
  tools.filter(({ kind, blocked }) => kind === "read" && !blocked);
const changeTools = ({ tools }: AutomationConnector) =>
  tools.filter(({ kind }) => kind !== "read");

/** "read and create a page", from the changes that `on` picks. */
function abilities(
  connector: AutomationConnector,
  on: (tool: Tool) => boolean,
) {
  const changes = changeTools(connector).filter(on).map(toolTitle).map(lower);
  const reads = readTools(connector).length > 0;
  if (changes.length === 0)
    return reads ? "Can only read" : "Can’t do anything";
  return `Can ${and.format([...(reads ? ["read"] : []), ...changes])}`;
}

/** One sentence for everything the agent reaches from this computer. */
function reach(agent: string, connectors: AutomationConnector[]): string {
  const usable = connectors.filter(
    (connector) => connector.allowed_here && isConnected(connector),
  );
  if (connectors.length === 0) return `${agent} has no connectors yet.`;
  const reads = usable.filter((connector) => readTools(connector).length > 0);
  const changes = usable.flatMap((connector) => {
    const on = changeTools(connector).filter(
      ({ enabled, blocked }) => enabled && !blocked,
    );
    return on.length > 0
      ? `${and.format(on.map(toolTitle).map(lower))} in ${connector.name}`
      : [];
  });
  const names = and.format(reads.map(({ name }) => name));
  if (changes.length === 0)
    return names
      ? `${agent} can read ${names}. It can’t change anything there.`
      : `${agent} can’t use a connector on this computer yet.`;
  const last = changes.at(-1);
  return `${agent} can ${[...(names ? [`read ${names}`] : []), ...changes.slice(0, -1)].map((part) => `${part}, `).join("")}${names || changes.length > 1 ? "and " : ""}${last}.`;
}

/** Why the agent can’t use a connector here, and what to do about it. */
function trouble(connector: AutomationConnector): {
  label: string;
  next: string;
  tone: "attention" | "neutral";
} | null {
  switch (connector.status) {
    case "disconnected":
      return {
        label: "Not connected",
        next: "Connect it in Settings → Plugins",
        tone: "attention",
      };
    case "sign_in_again":
      return {
        label: "Sign-in ended",
        next: "Sign in again in Settings → Plugins",
        tone: "attention",
      };
    case "keychain_locked":
      return {
        label: "Keychain locked",
        next: "A step that needs it fails until you unlock it",
        tone: "attention",
      };
    case "unavailable":
      return {
        label: connector.plugin
          ? `${connector.plugin} isn’t on this computer`
          : "Unavailable on this computer",
        next: "A step that needs it fails",
        tone: "neutral",
      };
    case "connected":
    case "session_only":
      return connector.allowed_here
        ? null
        : {
            label: "Not allowed on this computer",
            next: `${abilities(connector, ({ requested }) => requested)} on your other one`,
            tone: "attention",
          };
  }
}

const agentConnectorsRead = read({
  key: "automation-agent-connectors",
  call: automationsClient.agentConnectors,
  failure: "load the agent’s connectors",
});

/**
 * What an Automation agent can reach outside ticketd. Adding a connector lets it
 * read; each change has its own switch, because a run can’t ask.
 */
export function AgentConnectors({
  agentId,
  agentName,
}: {
  agentId: string;
  agentName: string;
}) {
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
  /** Rows the person opened or closed. Others open when a tool in them needs a choice. */
  const [opened, setOpened] = useState<Record<string, boolean>>({});
  const section = useRef<HTMLElement>(null);
  const add = useRef<HTMLButtonElement>(null);
  /** The connector whose control had focus when it was used. */
  const focused = useRef<string | null>(null);

  useLayoutEffect(() => {
    const id = focused.current;
    if (busy || !id) return;
    focused.current = null;
    if (section.current?.contains(document.activeElement)) return;
    // The control went with the change, so its row has the focus, or Add connector without a row.
    const row = Array.from(
      section.current?.querySelectorAll<HTMLElement>("[data-connector]") ?? [],
    ).find((element) => element.dataset.connector === id);
    (row?.querySelector("button") ?? add.current)?.focus();
  }, [busy]);

  async function choose(
    connector: string,
    enabled: boolean,
    tool?: AutomationConnectorToolKey | string,
    hereOnly = false,
  ) {
    // Controls keep their focus while a choice is saved, so they can still be pressed.
    if (busy) return;
    if (section.current?.contains(document.activeElement))
      focused.current = connector;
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

  const logos = useInstalledConnectorLogos(
    !!connectors?.some(({ id }) => id.startsWith("plugin:")),
  );
  const selected = connectors?.filter((connector) => connector.selected) ?? [];
  const available =
    connectors?.filter(
      (connector) => !connector.selected && isConnected(connector),
    ) ?? [];

  return (
    <ConnectorLogosContext value={logos}>
      <section
        ref={section}
        className="auto-agent-field"
        aria-label="Connectors"
      >
        <div className="agent-connectors-head">
          <span className="auto-agent-label">
            Connectors
            {connectors && <small>{reach(agentName, selected)}</small>}
          </span>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                ref={add}
                variant="ghost"
                size="compact"
                disabled={!connectors}
              >
                <DesktopIcon name="Plus" size={14} data-icon="inline-start" />
                Add connector
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {available.map(({ id, name }) => (
                <DropdownMenuItem
                  key={id}
                  disabled={busy}
                  onSelect={() => {
                    setOpened((current) => ({ ...current, [id]: true }));
                    void choose(id, true);
                  }}
                >
                  <ConnectorMark id={id} />
                  {name}
                </DropdownMenuItem>
              ))}
              {available.length === 0 && (
                <DropdownMenuItem disabled>
                  Connect a service in Settings → Plugins first
                </DropdownMenuItem>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
        {loadFailure && (
          <FailureAlert size="compact" failure={loadFailure} onRetry={retry} />
        )}
        {saveFailure && <FailureAlert size="compact" failure={saveFailure} />}
        {selected.length > 0 && (
          <SettingsList>
            {selected.map((connector) => (
              <ConnectorRow
                key={connector.id}
                agentName={agentName}
                connector={connector}
                busy={busy}
                open={opened[connector.id]}
                onOpenChange={(open) =>
                  setOpened((current) => ({ ...current, [connector.id]: open }))
                }
                onAllow={(tool) => void choose(connector.id, true, tool, true)}
                onChoose={(tool, on) => void choose(connector.id, on, tool)}
                onRemove={() => void choose(connector.id, false)}
              />
            ))}
            <SettingsListFooter>
              Anything off is blocked. A step that needs it fails; it never
              asks.
            </SettingsListFooter>
          </SettingsList>
        )}
      </section>
    </ConnectorLogosContext>
  );
}

function ConnectorRow({
  agentName,
  connector,
  busy,
  open: chosen,
  onOpenChange,
  onAllow,
  onChoose,
  onRemove,
}: {
  agentName: string;
  connector: AutomationConnector;
  busy: boolean;
  open: boolean | undefined;
  onOpenChange: (open: boolean) => void;
  /** Allows here what was chosen on another computer: reading, or one change. */
  onAllow: (tool?: Tool) => void;
  /** Turns one change on or off; a tool that is gone has only its name. */
  onChoose: (tool: Tool | string, on: boolean) => void;
  onRemove: () => void;
}) {
  const toolsId = useId();
  const connected = isConnected(connector);
  const problem = trouble(connector);
  // Until reading is allowed here, and once a connector is gone, there is nothing to choose.
  const expandable = connected
    ? connector.allowed_here
    : connector.status !== "unavailable";
  const needsChoice =
    connector.unavailable_tools.length > 0 ||
    connector.tools.some(({ requested, enabled }) => requested && !enabled);
  const open = expandable && (chosen ?? (connected && needsChoice));
  /** A row that opened for its last choice stays open once that is made. */
  const chooseTool = (tool: Tool | string, on: boolean) => {
    onOpenChange(true);
    onChoose(tool, on);
  };
  const name = (
    <>
      <ConnectorMark id={connector.id} />
      {connector.name}
    </>
  );
  return (
    <div
      className="agent-connector"
      role="group"
      aria-label={connector.name}
      data-connector={connector.id}
      data-open={open || undefined}
    >
      <div className="auto-agent-tool agent-connector-row">
        {expandable ? (
          <button
            type="button"
            className="auto-agent-tool-title agent-connector-open"
            aria-expanded={open}
            aria-controls={toolsId}
            aria-label={`What ${agentName} can do in ${connector.name}`}
            onClick={() => onOpenChange(!open)}
          >
            {name}
            <DesktopIcon name="ChevronDown" size={14} tone="muted" />
          </button>
        ) : (
          <span className="auto-agent-tool-title">{name}</span>
        )}
        <span className="auto-agent-tool-desc">
          {problem ? (
            <>
              <StatusLabel tone={problem.tone}>{problem.label}</StatusLabel>
              {problem.next}
            </>
          ) : (
            abilities(connector, ({ enabled, blocked }) => enabled && !blocked)
          )}
        </span>
        <span className="auto-agent-tool-control">
          {connected && !connector.allowed_here && (
            <Button
              variant="outline"
              size="compact"
              aria-disabled={busy || undefined}
              aria-label={`Allow here for ${connector.name} reads`}
              onClick={() => onAllow()}
            >
              Allow here
            </Button>
          )}
          <IconButton
            size="icon-row-action"
            label={`Remove ${connector.name} from ${agentName}`}
            tooltipLabel="Remove"
            tooltipSide="top"
            aria-disabled={busy || undefined}
            onClick={onRemove}
          >
            <DesktopIcon name="X" size={16} />
          </IconButton>
        </span>
      </div>
      {expandable && (
        <Expand id={toolsId} open={open}>
          <div className="agent-connector-tools">
            <ReadRow connector={connector} busy={busy} onTurnOff={onRemove} />
            {changeTools(connector).map((tool) => (
              <ChangeRow
                key={tool.tool}
                connector={connector}
                tool={tool}
                busy={busy}
                onAllow={() => {
                  onOpenChange(true);
                  onAllow(tool);
                }}
                onChoose={(on) => chooseTool(tool, on)}
              />
            ))}
            {connector.unavailable_tools.map((tool) => (
              <ToolRow
                key={tool}
                title={<code className="font-mono">{tool}</code>}
                description="Unavailable on this computer"
                control={
                  <Button
                    variant="ghost"
                    size="compact"
                    aria-label={`Turn off ${tool}`}
                    aria-disabled={busy || undefined}
                    onClick={() => chooseTool(tool, false)}
                  >
                    Turn off
                  </Button>
                }
              />
            ))}
          </div>
        </Expand>
      )}
    </div>
  );
}

function ToolRow({
  title,
  description,
  control,
}: {
  title: ReactNode;
  description: string;
  control: ReactNode;
}) {
  return (
    <div className="auto-agent-tool">
      <span className="auto-agent-tool-title">{title}</span>
      <span className="auto-agent-tool-desc">{description}</span>
      <span className="auto-agent-tool-control">{control}</span>
    </div>
  );
}

/** Reading comes with the connector, so turning it off removes the connector. */
function ReadRow({
  connector,
  busy,
  onTurnOff,
}: {
  connector: AutomationConnector;
  busy: boolean;
  onTurnOff: () => void;
}) {
  if (!connector.tools.some(({ kind }) => kind === "read")) return null;
  const [first, ...rest] = readTools(connector).map(toolTitle);
  return (
    <ToolRow
      title="Read"
      description={
        first
          ? [first, ...rest.map(lower)].join(", ")
          : "Blocked in Settings → Plugins"
      }
      control={
        <Switch
          size="compact"
          aria-label={`Read in ${connector.name}`}
          aria-description={`Turning this off removes ${connector.name}`}
          checked
          aria-disabled={busy || undefined}
          onCheckedChange={onTurnOff}
        />
      }
    />
  );
}

function ChangeRow({
  connector,
  tool,
  busy,
  onAllow,
  onChoose,
}: {
  connector: AutomationConnector;
  tool: Tool;
  busy: boolean;
  onAllow: () => void;
  onChoose: (on: boolean) => void;
}) {
  const title = toolTitle(tool);
  const label = `${title} in ${connector.name}`;
  const connected = isConnected(connector);
  const waiting = tool.requested && !tool.enabled;
  let state = "Blocked";
  if (tool.blocked) state = "Blocked in Settings → Plugins";
  else if (waiting) state = "Not allowed on this computer";
  else if (tool.enabled)
    state = connected
      ? "Runs without asking"
      : "Runs without asking once it’s connected";
  // A built-in tool that can’t check only adds something, so there is nothing to check.
  const unchecked =
    connector.id.startsWith("plugin:") &&
    tool.kind !== "send" &&
    !tool.can_read_back;
  return (
    <ToolRow
      title={title}
      description={
        unchecked ? `${state}. ticketd can’t check what is there first` : state
      }
      control={
        waiting ? (
          <>
            <Button
              variant="outline"
              size="compact"
              aria-label={`Allow here for ${label}`}
              disabled={tool.blocked || !connected}
              aria-disabled={busy || undefined}
              onClick={onAllow}
            >
              Allow here
            </Button>
            <Button
              variant="ghost"
              size="compact"
              aria-label={`Turn off ${label}`}
              aria-disabled={busy || undefined}
              onClick={() => onChoose(false)}
            >
              Turn off
            </Button>
          </>
        ) : (
          <Switch
            size="compact"
            aria-label={label}
            checked={tool.enabled}
            disabled={!tool.enabled && (tool.blocked || !connected)}
            aria-disabled={busy || undefined}
            onCheckedChange={onChoose}
          />
        )
      }
    />
  );
}
