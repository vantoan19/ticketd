import {
  Fragment,
  memo,
  useId,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { flushSync } from "react-dom";
import { Badge } from "@/components/ui/badge";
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

import { formatDay } from "@/lib/format";
import { fillRead, useRead, useWrote } from "@/lib/workspace-reads";
import { connectorToolsRead } from "./connector-reads";
import {
  connectorToolGroups,
  connectorToolKindIcons,
  connectorToolTitle,
  countTools,
  summarizeTools,
} from "./connector-tools";

type Kind = ConnectorToolSetting["kind"];
type Choice = ConnectorToolSetting["choice"];

type PendingChoice = {
  kinds: readonly Kind[];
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
    /** Every kind here must have a tool: a group's choice saves one kind at a time. */
    choose(
      kinds: readonly Kind[],
      choice: Choice,
      tool?: ConnectorToolSetting,
    ) {
      const previous = lastSave;
      const decision = { kinds, choice, tool };
      const target = tool ? `tool ${tool.tool}` : `group ${kinds[0]}`;
      const save: Promise<void> = (previous ?? Promise.resolve()).then(
        async () => {
          const failures = new Map(state.failures);
          failures.delete(target);
          try {
            for (const kind of kinds) {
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
                    failures.delete(`tool ${setting.tool}`);
                  }
                }
              }
              void wrote({
                fills: [fillRead(connectorToolsRead, connectorId, settings)],
              });
            }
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

const choices = [
  { value: "allow", label: "Allow" },
  { value: "ask", label: "Ask" },
  { value: "block", label: "Block" },
] satisfies { value: Choice; label: string }[];

const permissionHelp = {
  allow: { icon: "CircleCheck", description: "Runs without asking" },
  ask: { icon: "Hand", description: "Shows you exactly what will be sent" },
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

// Opening a group changes its geometry, but only a choice change should
// trigger the segmented control's selection projection.
const ConnectorToolChoice = memo(function ConnectorToolChoice({
  tool,
  value,
  waiting,
  choose,
}: {
  tool: ConnectorToolSetting;
  value: Choice;
  /** Blocked only because nobody chose yet, so choosing Block still counts. */
  waiting: boolean;
  choose: ReturnType<typeof createPermissionSaves>["choose"];
}) {
  const save = (choice: Choice) => choose([tool.kind], choice, tool);
  return (
    <SegmentedControl<Choice>
      value={value}
      aria-label={connectorToolTitle(tool)}
      options={labelsFor(tool.kind)}
      onValueChange={save}
      {...(waiting && { onReselect: save })}
    />
  );
});

function displaySetting(tool: ConnectorToolSetting, pending: PendingChoice[]) {
  let choice = tool.choice;
  let reviewed = !tool.review;
  for (const decision of pending) {
    if (!decision.kinds.includes(tool.kind)) continue;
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
  return { ...tool, choice, waiting: !reviewed };
}

function groupChoice(choices: Choice[]) {
  return choices.every((choice) => choice === choices[0])
    ? choices[0]
    : "mixed";
}

/** "read, send or change" */
const listed = (words: string[]) =>
  new Intl.ListFormat("en-GB", { type: "disjunction" }).format(words);

/** "1 runs without asking, 2 ask first and 1 is blocked" */
function countChoices(tools: { choice: Choice }[]) {
  const count = (choice: Choice) =>
    tools.filter((tool) => tool.choice === choice).length;
  const allowed = count("allow");
  const asks = count("ask");
  const blocked = count("block");
  return [
    allowed > 0 && (
      <Fragment key="allow">
        {allowed} {allowed === 1 ? "runs" : "run"} <b>without asking</b>
      </Fragment>
    ),
    asks > 0 && (
      <Fragment key="ask">
        {asks} <b>{asks === 1 ? "asks" : "ask"} first</b>
      </Fragment>
    ),
    blocked > 0 && (
      <Fragment key="block">
        {blocked} <b>{blocked === 1 ? "is" : "are"} blocked</b>
      </Fragment>
    ),
  ]
    .filter((part) => part !== false)
    .map((part, index, parts) => (
      <Fragment key={part.key}>
        {index > 0 && (index === parts.length - 1 ? " and " : ", ")}
        {part}
      </Fragment>
    ));
}

/** "ask before they send or change anything", for tools with one shared choice. */
function describeChoice(choice: Choice, verbs: string[]) {
  switch (choice) {
    case "allow":
      return (
        <>
          {verbs.length === 1 && verbs[0] === "read"
            ? "read"
            : `${listed(verbs)} anything`}{" "}
          <b>without asking</b>
        </>
      );
    case "ask":
      return (
        <>
          <b>ask before</b> they {listed(verbs)} anything
        </>
      );
    case "block":
      return (
        <>
          <b>can’t</b> {listed(verbs)} anything
        </>
      );
  }
}

/** The choices in force, in words. */
function PermissionSummary({ tools }: { tools: ConnectorToolSetting[] }) {
  const reads = tools.filter((tool) => tool.kind === "read");
  const changes = tools.filter((tool) => tool.kind !== "read");
  const verbs = (["send", "change", "delete"] as const).filter((kind) =>
    changes.some((tool) => tool.kind === kind),
  );
  const read = groupChoice(reads.map((tool) => tool.choice));
  const change = groupChoice(changes.map((tool) => tool.choice));
  const mixed = read === "mixed" || change === "mixed";
  const parts: ReactNode[] = [];
  if (read && read !== "mixed" && read === change) {
    parts.push(describeChoice(read, ["read", ...verbs]));
  } else {
    if (read && read !== "mixed") parts.push(describeChoice(read, ["read"]));
    if (change && change !== "mixed") parts.push(describeChoice(change, verbs));
  }
  return (
    <span className="connector-tool-summary">
      <CrossfadeText>
        In your Chats
        {parts.length > 0 && (
          <>
            , agents {parts[0]}
            {parts[1] && <> and {parts[1]}</>}
          </>
        )}
        {mixed && (
          <>
            {parts.length > 0 ? ". Of" : ", of"}{" "}
            {read === "mixed" && (
              <>
                the reads, {countChoices(reads)}
                {change === "mixed" && ". Of "}
              </>
            )}
            {change === "mixed" && <>the changes, {countChoices(changes)}</>}
          </>
        )}
        .
      </CrossfadeText>
    </span>
  );
}

export function ConnectorPermissions({
  connectorId,
  changedBy,
}: {
  connectorId: PluginConnector["id"];
  /** The service's name, while its changed tools are the next thing to fix. */
  changedBy?: string | undefined;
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
  // A choice for "Send and change" is two saves. The sentence waits for both.
  const [inForce, setInForce] = useState(tools);
  if (!saving && inForce !== tools) setInForce(tools);
  const displayed = tools?.map((tool) => displaySetting(tool, pending)) ?? [];

  return (
    <SettingsSection
      title="What agents can do"
      caption={
        inForce?.length ? <PermissionSummary tools={inForce} /> : undefined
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
          {connectorToolGroups.map(({ id: kind, title, ...groupOf }) => {
            const inGroup = (tool: ConnectorToolSetting) =>
              groupOf.kinds.some((entry) => entry === tool.kind);
            const group = tools.filter(inGroup);
            if (group.length === 0) return null;
            const displayedGroup = displayed.filter(inGroup);
            const kinds = groupOf.kinds.filter((entry) =>
              group.some((tool) => tool.kind === entry),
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
            const newCount = displayedGroup.filter(
              (tool) => tool.review === "new" && tool.waiting,
            ).length;
            const groupDescription = expanded
              ? countTools(group.length)
              : summarizeTools(group);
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
                      <DesktopIcon
                        name={connectorToolKindIcons[kind]}
                        size={18}
                      />
                      <span className="connector-tool-toggle-title">
                        {title}
                        <DesktopIcon
                          name="ChevronDown"
                          size={14}
                          tone="muted"
                        />
                        {newCount > 0 && (
                          <Badge size="sm" variant="filled" aria-hidden="true">
                            {newCount} new
                          </Badge>
                        )}
                      </span>
                      <span
                        className="settings-list-row-description"
                        id={`${groupId}-count`}
                        aria-hidden="true"
                      >
                        <CrossfadeText>{groupDescription}</CrossfadeText>
                        {newCount > 0 && (
                          <span className="sr-only">. {newCount} new</span>
                        )}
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
                          data-connector-group-choice={selection}
                          aria-label={`Choose for ${title} tools`}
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
                          <DesktopIcon
                            name="ChevronDown"
                            size={14}
                            tone="muted"
                          />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent
                        align="end"
                        data-connector-choice-menu=""
                      >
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
                                choose(kinds, value);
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
                      title={
                        <>
                          {connectorToolTitle(tool)}
                          {tool.review === "new" &&
                            displayedGroup[index]?.waiting && (
                              <Badge
                                size="sm"
                                variant="filled"
                                className="ms-2"
                              >
                                New
                              </Badge>
                            )}
                        </>
                      }
                      description={
                        changedBy && tool.service_changed
                          ? `${changedBy} changed this tool. Connect again to use it.`
                          : tool.review
                            ? tool.review === "new"
                              ? "Blocked until you choose."
                              : "This tool changed. Blocked until you choose."
                            : tool.always_at
                              ? `You chose Always allow in a Chat · ${formatDay(tool.always_at)}`
                              : tool.connector.startsWith("plugin:") &&
                                tool.description
                      }
                      trailing={
                        <ConnectorToolChoice
                          tool={tool}
                          value={displayedGroup[index]?.choice ?? tool.choice}
                          waiting={displayedGroup[index]?.waiting ?? false}
                          choose={choose}
                        />
                      }
                    />
                  ))}
                </Expand>
              </div>
            );
          })}
          <SettingsListFooter>
            Ask shows you exactly what will be sent, even with full access. Each
            Automation agent has its own list.
          </SettingsListFooter>
        </SettingsList>
      )}
    </SettingsSection>
  );
}
