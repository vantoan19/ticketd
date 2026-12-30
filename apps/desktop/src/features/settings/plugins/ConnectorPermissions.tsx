import { useId, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { CrossfadeText, Expand } from "@/components/ui/motion";
import { SegmentedControl } from "@/components/ui/segmented-control";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  pluginsClient,
  type ConnectorToolSetting,
  type PluginConnector,
} from "@/lib/api/plugins";

import { fillRead, useRead, useWrote } from "@/lib/workspace-reads";
import { connectorToolsRead } from "./connector-reads";

type Kind = ConnectorToolSetting["kind"];
type Choice = ConnectorToolSetting["choice"];

const kinds: Record<Kind, string> = {
  read: "Read",
  send: "Send",
  change: "Change",
  delete: "Delete",
};

const choices = [
  { value: "allow", label: "Allow" },
  { value: "ask", label: "Ask" },
  { value: "block", label: "Block" },
] satisfies { value: Choice; label: string }[];

function labelsFor(kind: Kind) {
  return choices.filter(
    (option) => kind !== "delete" || option.value !== "allow",
  );
}

function toolName(tool: string) {
  const title = tool.replaceAll("_", " ");
  return title.charAt(0).toUpperCase() + title.slice(1);
}

function summarize(tools: ConnectorToolSetting[]) {
  const allowed = tools.filter((tool) => tool.choice === "allow").length;
  const asks = tools.filter((tool) => tool.choice === "ask").length;
  const blocked = tools.length - allowed - asks;
  const counts = [
    allowed
      ? `${allowed} ${allowed === 1 ? "runs" : "run"} without asking`
      : "",
    asks ? `${asks} ${asks === 1 ? "asks" : "ask"} first` : "",
    blocked ? `${blocked} ${blocked === 1 ? "is" : "are"} blocked` : "",
  ].filter(Boolean);
  const total = `${tools.length} ${tools.length === 1 ? "tool" : "tools"}`;
  return `In your Chats, ${new Intl.ListFormat(undefined).format(counts)} out of ${total}.`;
}

export function ConnectorPermissions({
  connectorId,
}: {
  connectorId: PluginConnector["id"];
}) {
  const {
    value: tools,
    failure: readFailure,
    retry,
  } = useRead(connectorToolsRead, connectorId);
  const wrote = useWrote();
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const groupTriggers = useRef<Partial<Record<Kind, HTMLButtonElement | null>>>(
    {},
  );
  const [openKind, setOpenKind] = useState<Kind | null>(null);
  const prefix = useId();

  async function choose(
    kind: Kind,
    choice: Choice,
    tool?: ConnectorToolSetting,
  ) {
    if (savingRef.current) return;
    savingRef.current = true;
    setSaving(true);
    setFailure(null);
    try {
      const settings = await pluginsClient.chooseTools(
        connectorId,
        kind,
        choice,
        tool,
      );
      void wrote({
        fills: [fillRead(connectorToolsRead, connectorId, settings)],
      });
    } catch (reason) {
      setFailure(describeFailure(reason, "save tool settings"));
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  }

  return (
    <SettingsSection
      title="What agents can do"
      caption={
        tools?.length ? (
          <CrossfadeText>{summarize(tools)}</CrossfadeText>
        ) : undefined
      }
    >
      <p role="status" className="sr-only">
        {saving ? "Saving tool settings…" : ""}
      </p>
      {failure && <FailureAlert size="compact" failure={failure} />}
      {readFailure && (
        <FailureAlert size="compact" failure={readFailure} onRetry={retry} />
      )}
      {!tools && !readFailure && <p role="status">Loading tool settings…</p>}
      {tools?.length === 0 && (
        <p className="text-sm text-muted-foreground">No tools are available.</p>
      )}
      {tools && tools.length > 0 && (
        <SettingsList aria-busy={saving || undefined}>
          {(Object.keys(kinds) as Kind[]).map((kind) => {
            const group = tools.filter((tool) => tool.kind === kind);
            const first = group[0];
            if (!first) return null;
            const selection = group.every(
              (tool) => tool.choice === first.choice,
            )
              ? first.choice
              : "mixed";
            const expanded = openKind === kind;
            const groupId = `${prefix}-${kind}`;
            return (
              <div key={kind} className="connector-tool-group">
                <SettingsRow
                  title={
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      className="-ml-2"
                      data-connector-tool-toggle=""
                      aria-expanded={expanded}
                      aria-controls={groupId}
                      onClick={() => setOpenKind(expanded ? null : kind)}
                    >
                      <DesktopIcon name="ChevronRight" />
                      {kinds[kind]}
                    </Button>
                  }
                  description={
                    group.length === 1
                      ? toolName(first.tool)
                      : `${group.length} tools`
                  }
                  trailing={
                    <DropdownMenu modal={false}>
                      <DropdownMenuTrigger asChild>
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          aria-label={`Choose for ${kinds[kind]} tools`}
                          ref={(button) => {
                            groupTriggers.current[kind] = button;
                          }}
                        >
                          {choices.find((option) => option.value === selection)
                            ?.label ?? "Mixed"}
                          <DesktopIcon name="ChevronDown" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        <DropdownMenuRadioGroup value={selection}>
                          {labelsFor(kind).map(({ value, label }) => (
                            <DropdownMenuRadioItem
                              key={value}
                              value={value}
                              onSelect={() => {
                                // Keep focus out of the closing menu before it becomes inert.
                                groupTriggers.current[kind]?.focus({
                                  preventScroll: true,
                                });
                                void choose(kind, value);
                              }}
                            >
                              {label}
                            </DropdownMenuRadioItem>
                          ))}
                        </DropdownMenuRadioGroup>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  }
                />
                <Expand id={groupId} open={expanded}>
                  {group.map((tool) => (
                    <SettingsRow
                      key={tool.tool}
                      tight
                      title={toolName(tool.tool)}
                      description={
                        tool.review
                          ? `${tool.review === "new" ? "New tool" : "Tool changed"}. Blocked until you choose.`
                          : tool.always_at
                            ? `You chose Always allow in a Chat · ${new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" }).format(new Date(tool.always_at))}`
                            : tool.description
                      }
                      trailing={
                        <SegmentedControl
                          value={tool.choice}
                          aria-label={toolName(tool.tool)}
                          options={labelsFor(kind)}
                          onValueChange={(choice) =>
                            void choose(kind, choice, tool)
                          }
                        />
                      }
                    />
                  ))}
                </Expand>
              </div>
            );
          })}
          <SettingsListFooter>
            Ask shows the exact input before the tool runs. Changes to these
            settings apply on this computer.
          </SettingsListFooter>
        </SettingsList>
      )}
    </SettingsSection>
  );
}
