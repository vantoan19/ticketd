import { useId, useRef, useState, useSyncExternalStore } from "react";
import { flushSync } from "react-dom";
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

type PendingChoice = {
  kind: Kind;
  choice: Choice;
  tool: ConnectorToolSetting | undefined;
};

type WriteReport = ReturnType<typeof useWrote>;
type SaveState = {
  pending: PendingChoice[];
  failures: ReadonlyMap<string, FailureDescription>;
};

function createPermissionSaves(
  connectorId: PluginConnector["id"],
  wrote: WriteReport,
) {
  let state: SaveState = { pending: [], failures: new Map() };
  let lastSave: Promise<void> | null = null;
  const listeners = new Set<() => void>();

  function publish(next: SaveState) {
    state = next;
    listeners.forEach((listener) => listener());
  }

  return {
    snapshot: () => state,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    choose(kind: Kind, choice: Choice, tool?: ConnectorToolSetting) {
      const previous = lastSave;
      const decision = { kind, choice, tool };
      const target = JSON.stringify([kind, tool?.tool]);
      const save: Promise<void> = (previous ?? Promise.resolve()).then(
        async () => {
          const failures = new Map(state.failures);
          failures.delete(target);
          try {
            const settings = await pluginsClient.chooseTools(
              connectorId,
              kind,
              choice,
              tool,
            );
            if (!tool) {
              for (const setting of settings) {
                if (
                  setting.kind === kind &&
                  !setting.review &&
                  setting.choice === choice
                ) {
                  failures.delete(JSON.stringify([kind, setting.tool]));
                }
              }
            }
            void wrote({
              fills: [fillRead(connectorToolsRead, connectorId, settings)],
            });
          } catch (reason) {
            failures.set(target, describeFailure(reason, "save tool settings"));
          } finally {
            if (lastSave === save) lastSave = null;
            publish({
              pending: state.pending.filter((entry) => entry !== decision),
              failures,
            });
          }
        },
      );
      lastSave = save;
      publish({ ...state, pending: [...state.pending, decision] });
    },
  };
}

// useWrote returns the same method for the lifetime of WorkspaceReads. Keeping
// the queue there prevents a reopened connector from writing ahead of its saves.
const permissionSaves = new WeakMap<
  WriteReport,
  Map<PluginConnector["id"], ReturnType<typeof createPermissionSaves>>
>();

function savesFor(wrote: WriteReport, connectorId: PluginConnector["id"]) {
  let byConnector = permissionSaves.get(wrote);
  if (!byConnector) {
    byConnector = new Map();
    permissionSaves.set(wrote, byConnector);
  }
  let saves = byConnector.get(connectorId);
  if (!saves) {
    saves = createPermissionSaves(connectorId, wrote);
    byConnector.set(connectorId, saves);
  }
  return saves;
}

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

const permissionHelp = {
  allow: { icon: "CircleCheck", description: "Runs without asking" },
  ask: { icon: "Hand", description: "Shows the exact input first" },
  block: { icon: "Ban", description: "Agents can’t use it" },
} as const;

function ChoiceIcon({ choice }: { choice: Choice }) {
  return (
    <DesktopIcon
      name={permissionHelp[choice].icon}
      size={14}
      tone={choice === "allow" ? "ready" : "muted"}
    />
  );
}

function labelsFor(kind: Kind) {
  return choices.filter(
    (option) => kind !== "delete" || option.value !== "allow",
  );
}

function toolName(tool: string) {
  const title = tool.replaceAll("_", " ");
  return title.charAt(0).toUpperCase() + title.slice(1);
}

function displaySetting(tool: ConnectorToolSetting, pending: PendingChoice[]) {
  let choice = tool.choice;
  let reviewed = !tool.review;
  for (const decision of pending) {
    if (decision.kind !== tool.kind) continue;
    if (decision.tool) {
      if (
        decision.tool.tool !== tool.tool ||
        decision.tool.revision !== tool.revision
      )
        continue;
      reviewed = true;
    }
    // A group choice skips tools waiting for an individual review.
    if (reviewed) choice = decision.choice;
  }
  return { ...tool, choice, selection: reviewed ? choice : ("" as const) };
}

function groupChoice(choices: Choice[]) {
  return choices.every((choice) => choice === choices[0])
    ? choices[0]
    : "mixed";
}

function summarize(tools: ConnectorToolSetting[], saving: boolean) {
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
  return `${saving ? "After saving" : "In your Chats"}, ${new Intl.ListFormat(undefined).format(counts)} out of ${total}.`;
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
  const { choose, subscribe, snapshot } = savesFor(useWrote(), connectorId);
  const { pending, failures } = useSyncExternalStore(subscribe, snapshot);
  const failure = [...failures.values()].at(-1);
  const groupTriggers = useRef<Partial<Record<Kind, HTMLButtonElement | null>>>(
    {},
  );
  const [openKind, setOpenKind] = useState<Kind | null>(null);
  const [instantCloseKind, setInstantCloseKind] = useState<Kind | null>(null);
  const prefix = useId();

  function toggleGroup(kind: Kind, button: HTMLButtonElement) {
    const next = openKind === kind ? null : kind;
    if (openKind && next) {
      // Collapse the preceding list before scrolling. A long exit transition
      // would move the button back out of view after scrollIntoView returns.
      flushSync(() => {
        setInstantCloseKind(openKind);
        setOpenKind(next);
      });
      button.scrollIntoView?.({ block: "nearest" });
    } else {
      setInstantCloseKind(null);
      setOpenKind(next);
    }
  }

  const saving = pending.length > 0;
  const displayed = tools?.map((tool) => displaySetting(tool, pending)) ?? [];

  return (
    <SettingsSection
      title="What agents can do"
      caption={
        displayed.length ? (
          <CrossfadeText>{summarize(displayed, saving)}</CrossfadeText>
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
      {!tools && !readFailure && (
        <p className="plugin-read-message" role="status">
          Loading tool settings…
        </p>
      )}
      {tools?.length === 0 && (
        <p className="plugin-read-message">No tools are available.</p>
      )}
      {tools && tools.length > 0 && (
        <SettingsList
          className="connector-tool-list"
          aria-busy={saving || undefined}
        >
          {(Object.keys(kinds) as Kind[]).map((kind) => {
            const group = tools.filter((tool) => tool.kind === kind);
            const first = group[0];
            if (!first) return null;
            const displayedGroup = displayed.filter(
              (tool) => tool.kind === kind,
            );
            const selection = groupChoice(
              displayedGroup.map((tool) => tool.choice),
            );
            const confirmedSelection = groupChoice(
              group.map((tool) => tool.choice),
            );
            const choiceLabel =
              choices.find((option) => option.value === selection)?.label ??
              "Mixed";
            const expanded = openKind === kind;
            const groupId = `${prefix}-${kind}`;
            return (
              <div
                key={kind}
                className="connector-tool-group"
                data-instant-close={instantCloseKind === kind || undefined}
              >
                <SettingsRow
                  className="connector-tool-group-row"
                  title={
                    <button
                      type="button"
                      className="connector-tool-toggle"
                      data-connector-tool-toggle=""
                      aria-expanded={expanded}
                      aria-controls={groupId}
                      aria-describedby={`${groupId}-count`}
                      onClick={(event) =>
                        toggleGroup(kind, event.currentTarget)
                      }
                    >
                      <DesktopIcon name="ChevronRight" />
                      <span>{kinds[kind]}</span>
                      <span
                        className="settings-list-row-description"
                        id={`${groupId}-count`}
                        aria-hidden="true"
                      >
                        {group.length === 1
                          ? toolName(first.tool)
                          : `${group.length} tools`}
                      </span>
                    </button>
                  }
                  trailing={
                    <DropdownMenu modal={false}>
                      <DropdownMenuTrigger asChild>
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          data-connector-group-choice=""
                          aria-label={`Choose for ${kinds[kind]} tools`}
                          aria-describedby={`${groupId}-choice`}
                          ref={(button) => {
                            groupTriggers.current[kind] = button;
                          }}
                        >
                          {selection && selection !== "mixed" && (
                            <ChoiceIcon choice={selection} />
                          )}
                          <span className="connector-tool-choice-label">
                            {choiceLabel}
                          </span>
                          <span className="sr-only" id={`${groupId}-choice`}>
                            {selection === confirmedSelection
                              ? "Current choice"
                              : "Pending choice"}
                            : {choiceLabel}
                          </span>
                          <DesktopIcon name="ChevronDown" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        <DropdownMenuRadioGroup value={selection}>
                          {labelsFor(kind).map(({ value, label }) => (
                            <DropdownMenuRadioItem
                              key={value}
                              value={value}
                              aria-label={label}
                              aria-describedby={`${groupId}-${value}`}
                              textValue={label}
                              onSelect={() => {
                                // Keep focus out of the closing menu before it becomes inert.
                                groupTriggers.current[kind]?.focus({
                                  preventScroll: true,
                                });
                                choose(kind, value);
                              }}
                            >
                              <ChoiceIcon choice={value} />
                              <span className="connector-tool-choice-copy grid">
                                {label}
                                <span
                                  id={`${groupId}-${value}`}
                                  className="text-muted-foreground"
                                >
                                  {permissionHelp[value].description}
                                </span>
                              </span>
                            </DropdownMenuRadioItem>
                          ))}
                        </DropdownMenuRadioGroup>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  }
                />
                <Expand id={groupId} open={expanded}>
                  {group.map((tool, index) => (
                    <SettingsRow
                      key={tool.tool}
                      className="connector-tool-row"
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
                        <SegmentedControl<Choice | "">
                          value={
                            displayedGroup[index]?.selection ??
                            (tool.review ? "" : tool.choice)
                          }
                          aria-label={toolName(tool.tool)}
                          options={labelsFor(kind)}
                          onValueChange={(choice) => {
                            if (choice) choose(kind, choice, tool);
                          }}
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
