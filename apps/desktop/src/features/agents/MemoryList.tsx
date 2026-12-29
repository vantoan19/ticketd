import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Disclosure } from "@/components/ui/disclosure";
import { FailureAlert } from "@/components/ui/failure-alert";
import { LoadingRows } from "@/components/ui/loading-rows";
import { IconButton } from "@/components/ui/icon-button";
import { SearchInput } from "@/components/ui/search-input";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Tooltip } from "@/components/ui/tooltip";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import {
  memoryClient,
  scopeName,
  useAgentMemories,
  type AgentMemory,
} from "@/features/agents/memory";
import { useMemoryDraft } from "@/features/agents/memory-draft";
import { MemoryFields } from "@/features/agents/MemoryForm";
import type { Project } from "@/lib/api/client";
import { listTime, plural } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import "@/features/agents/profile.css";

type Projects = readonly Project[] | undefined;
type Change = ReturnType<typeof useAgentMemories>["change"];

/** More saved memories than this are searched and grouped by where they apply. */
const MANY = 8;
/** Rows shown before "Show more": in the first group, and in each after it. */
const FIRST = 6;
const LATER = 3;
const ALL = "all";
const PRIVACY =
  "People who can open your workspace sync files can read saved memories. A forgotten memory can remain in backups, file history and earlier Chats.";

/** The day a memory was saved: "Today", a weekday, then a date. */
const savedDay = (timestamp: string, now: number) =>
  new Date(timestamp).toDateString() === new Date(now).toDateString()
    ? "Today"
    : listTime(timestamp, now);

const scopeKey = ({ scope }: AgentMemory) =>
  !scope ? "unknown" : scope.kind === "project" ? scope.project_id : scope.kind;

/** Saved memories by where they apply, the fullest first. */
function grouped(memories: AgentMemory[], projects: Projects) {
  const groups = new Map<string, AgentMemory[]>();
  for (const memory of memories) {
    const key = scopeKey(memory);
    groups.set(key, [...(groups.get(key) ?? []), memory]);
  }
  return [...groups]
    .map(([key, items]) => ({
      key,
      name: scopeName(items[0]?.scope ?? null, projects),
      items: [...items].sort((a, b) =>
        b.created_at.localeCompare(a.created_at),
      ),
    }))
    .sort((a, b) => b.items.length - a.items.length);
}

/** What one Agent remembers: inspect, add, correct, forget. */
export function MemoryList({
  agent,
  projects,
  onTeach,
}: {
  agent: Pick<Agent, "id" | "name" | "handle" | "avatar" | "runs_with">;
  projects?: Projects;
  onTeach: () => void;
}) {
  const { memories, loaded, failure, change } = useAgentMemories(agent.id);
  /** The memory in the dialog: null for a new one. */
  const [editing, setEditing] = useState<AgentMemory | null | undefined>();
  const [forgotten, setForgotten] = useState<AgentMemory | null>(null);
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState(ALL);
  const [opened, setOpened] = useState<string[]>([]);
  const [asked, setAsked] = useState<{ harness: string; isolated: boolean }>();
  const { harness } = agent.runs_with;
  useEffect(() => {
    let current = true;
    memoryClient.isolated(harness).then(
      (isolated) => current && setAsked({ harness, isolated }),
      // Only the note is missing; the core still leaves memory out where it must.
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [harness]);

  const forget = (id: string) =>
    void change(
      async () => setForgotten(await memoryClient.forget(id)),
      "forget the memory",
    );
  // Undo saves it again as a new memory: a forgotten one never returns.
  const undo = () => {
    const was = forgotten;
    if (!was?.scope) return;
    const applies = was.scope;
    // Gone at once, so a second press cannot bring it back twice.
    setForgotten(null);
    void change(
      () =>
        memoryClient.save(agent.id, {
          text: was.text,
          scope: applies,
          source: was.source,
        }),
      "bring the memory back",
    ).then((restored) => !restored && setForgotten(was));
  };

  const suggested = memories.filter((memory) => memory.status === "suggested");
  const kept = memories.filter((memory) => memory.status !== "suggested");
  const many = kept.length > MANY;
  const groups = grouped(kept, projects);
  const words = query.trim().toLowerCase();
  const shown = !many
    ? [{ key: ALL, name: "", items: kept }]
    : groups
        .filter((group) => scope === ALL || group.key === scope)
        .map((group) => ({
          ...group,
          items: group.items.filter((memory) =>
            memory.text.toLowerCase().includes(words),
          ),
        }))
        .filter((group) => group.items.length);
  const row = (memory: AgentMemory) => (
    <MemoryRow
      key={memory.id}
      memory={memory}
      projects={projects}
      grouped={many}
      change={change}
      onOpen={() => setEditing(memory)}
    />
  );

  return (
    <section className="agent-memory" aria-label="Memories">
      <header>
        <h2>
          Memory
          {many && <span>{kept.length}</span>}
        </h2>
        <Button variant="edge" size="control" onClick={() => setEditing(null)}>
          <DesktopIcon name="Plus" data-icon="inline-start" />
          Add memory
        </Button>
      </header>
      <p className="agent-memory-lead">
        {many
          ? `Only @${agent.handle} can recall these. They sync across your desktops.`
          : `Only @${agent.handle} can recall these memories. Saved memories sync across your desktops.`}
      </p>
      {!many && (
        <div className="agent-memory-privacy">
          <Disclosure label="Storage and privacy" iconSize={14}>
            <p className="agent-hint">{PRIVACY}</p>
          </Disclosure>
        </div>
      )}
      {asked?.harness === harness && !asked.isolated && (
        <p className="agent-hint">
          Not used with this app: it can’t keep memory to one Agent.
        </p>
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {suggested.length > 0 && (
        <SuggestedMemories
          agent={agent}
          memories={suggested}
          projects={projects}
          change={change}
        />
      )}
      {forgotten && (
        <p className="agent-memory-undo" role="status">
          <span>Memory removed</span>
          <Button variant="ghost" size="control" onClick={undo}>
            <DesktopIcon name="Undo2" data-icon="inline-start" />
            Undo
          </Button>
        </p>
      )}
      {many ? (
        <div className="agent-memory-tools">
          <SearchInput
            variant="filled"
            aria-label="Find a memory"
            placeholder="Find a memory…"
            value={query}
            onValueChange={setQuery}
          />
          <SegmentedControl
            aria-label="Applies to"
            className="auto-cols-max"
            value={scope}
            onValueChange={setScope}
            options={[
              { value: ALL, label: "All" },
              ...groups.map(({ key, name }) => ({ value: key, label: name })),
            ]}
          />
        </div>
      ) : (
        kept.length > 0 && <h3>Saved memories</h3>
      )}
      {shown.map((group, index) => {
        const limit =
          !many || words || opened.includes(group.key)
            ? group.items.length
            : index
              ? LATER
              : FIRST;
        return (
          <section
            key={group.key}
            className="agent-memory-group"
            aria-label={group.name || "Saved memories"}
          >
            {many && (
              <h3>
                {group.name}
                <span>{group.items.length}</span>
              </h3>
            )}
            <ul>{group.items.slice(0, limit).map(row)}</ul>
            {group.items.length > limit && (
              <div className="agent-memory-more">
                <Button
                  variant="ghost"
                  size="control"
                  onClick={() => setOpened([...opened, group.key])}
                >
                  Show {group.items.length - limit} more
                </Button>
              </div>
            )}
          </section>
        );
      })}
      {many && !shown.length && (
        <p className="agent-hint">No memory matches.</p>
      )}
      {!loaded && !failure && <LoadingRows kind="side" count={3} />}
      {loaded && !kept.length && (
        <p className="agent-hint agent-memory-none">
          No saved memories yet. Tell {agent.name} what to remember in Chat.
        </p>
      )}
      {!many && (
        <div className="agent-memory-teach">
          <Button variant="ghost" size="control" onClick={onTeach}>
            <DesktopIcon name="MessageSquare" data-icon="inline-start" />
            Teach in Chat
            <DesktopIcon name="ArrowRight" data-icon="inline-end" />
          </Button>
        </div>
      )}
      {editing !== undefined && (
        <MemoryDialog
          memory={editing}
          projects={projects}
          // A long list has no room for the note; say it where one is saved.
          note={many ? PRIVACY : undefined}
          onClose={() => setEditing(undefined)}
          onForget={(id) => {
            setEditing(undefined);
            forget(id);
          }}
          onSave={(text, applies) =>
            change(
              () =>
                editing
                  ? memoryClient.edit(editing.id, text, applies)
                  : memoryClient.save(agent.id, {
                      text,
                      scope: applies,
                      source: null,
                    }),
              "save the memory",
            ).then((done) => done && setEditing(undefined))
          }
        />
      )}
    </section>
  );
}

function MemoryRow({
  memory,
  projects,
  grouped,
  change,
  onOpen,
}: {
  memory: AgentMemory;
  projects: Projects;
  /** Under a heading that already says where it applies. */
  grouped: boolean;
  change: Change;
  onOpen: () => void;
}) {
  const now = useNow();
  return (
    <li>
      <button
        type="button"
        className={grouped ? "agent-memory-line" : "agent-memory-row"}
        onClick={onOpen}
      >
        {!grouped && <DesktopIcon name="BookMarked" />}
        <span>
          <Tooltip content={memory.text} overflowOnly>
            <strong>{memory.text}</strong>
          </Tooltip>
          {!grouped && <small>{scopeName(memory.scope, projects)}</small>}
        </span>
        {grouped ? (
          <time dateTime={memory.created_at}>
            {savedDay(memory.created_at, now)}
          </time>
        ) : (
          <DesktopIcon name="ChevronRight" size={14} />
        )}
      </button>
      {memory.status === "conflicted" && (
        <div className="agent-memory-conflict">
          <p className="agent-hint">
            Changed on two desktops. Not used until you choose.
          </p>
          {memory.alternatives.map(
            ({ text, scope }, index) =>
              scope && (
                <div key={index} className="agent-home-suggestion">
                  <Button
                    size="control"
                    variant="outline"
                    onClick={() =>
                      void change(
                        () => memoryClient.edit(memory.id, text, scope),
                        "save the memory",
                      )
                    }
                  >
                    Keep “{text}”
                  </Button>
                  <span className="agent-hint">
                    {scopeName(scope, projects)}
                  </span>
                </div>
              ),
          )}
        </div>
      )}
    </li>
  );
}

const accept = (change: Change, id: string) =>
  change(() => memoryClient.accept(id), "save the memory");
const decline = (change: Change, id: string) =>
  change(() => memoryClient.decline(id), "dismiss the suggestion");

/** What the Agent offered to remember; nothing is saved until it is kept. */
function SuggestedMemories({
  agent,
  memories,
  projects,
  change,
}: {
  agent: Pick<Agent, "id" | "avatar">;
  memories: AgentMemory[];
  projects: Projects;
  change: Change;
}) {
  const [only, more] = memories;
  if (only && !more)
    return (
      <section className="agent-memory-offer" aria-label="Suggested memory">
        <header>
          <AgentFace agent={agent} size={28} />
          <h3>Suggested memory</h3>
        </header>
        <p>{only.text}</p>
        <div className="agent-home-suggestion">
          <Button
            variant="edge"
            size="control"
            onClick={() => void accept(change, only.id)}
          >
            <DesktopIcon name="Check" data-icon="inline-start" />
            {only.scope?.kind === "all_projects"
              ? "Remember across Projects"
              : `Remember in ${scopeName(only.scope, projects)}`}
          </Button>
          <Button
            variant="ghost-foreground"
            size="control"
            onClick={() => void decline(change, only.id)}
          >
            Decline
          </Button>
        </div>
      </section>
    );
  return (
    <section className="agent-memory-offers" aria-label="Suggested memories">
      <header>
        <h3>{plural(memories.length, "suggestion")}</h3>
        <Button
          variant="ghost-foreground"
          size="control"
          onClick={() =>
            void memories.reduce<Promise<unknown>>(
              (before, memory) => before.then(() => accept(change, memory.id)),
              Promise.resolve(),
            )
          }
        >
          Keep all
        </Button>
      </header>
      <ul>
        {memories.map((memory) => (
          <li key={memory.id}>
            <span>{memory.text}</span>
            <IconButton
              label={
                memory.scope?.kind === "all_projects"
                  ? "Keep across Projects"
                  : `Keep in ${scopeName(memory.scope, projects)}`
              }
              size="icon-control"
              onClick={() => void accept(change, memory.id)}
            >
              <DesktopIcon name="Check" />
            </IconButton>
            <IconButton
              label="Decline"
              size="icon-control"
              onClick={() => void decline(change, memory.id)}
            >
              <DesktopIcon name="X" />
            </IconButton>
          </li>
        ))}
      </ul>
    </section>
  );
}

function MemoryDialog({
  memory,
  projects,
  onClose,
  onSave,
  onForget,
  note,
}: {
  memory: AgentMemory | null;
  projects: Projects;
  note?: string | undefined;
  onClose: () => void;
  onSave: (
    text: string,
    scope: ReturnType<typeof useMemoryDraft>["scope"],
  ) => Promise<unknown>;
  onForget: (id: string) => void;
}) {
  const draft = useMemoryDraft(memory ?? undefined);
  const [saving, setSaving] = useState(false);
  return (
    <DialogShell
      variant="centered"
      open
      size="sm"
      onOpenChange={(open) => !open && onClose()}
      title={memory ? "Edit memory" : "Add memory"}
      primaryLabel="Save memory"
      blockedReason={draft.text.trim() ? null : "Write what to remember."}
      busy={saving}
      onSubmit={() => {
        // A second press would save it twice.
        if (saving) return;
        setSaving(true);
        void onSave(draft.text, draft.scope).finally(() => setSaving(false));
      }}
      footerLeading={
        memory && (
          <Button
            type="button"
            variant="ghost-destructive"
            size="control"
            onClick={() => onForget(memory.id)}
          >
            <DesktopIcon name="Trash2" data-icon="inline-start" />
            Forget
          </Button>
        )
      }
    >
      <MemoryFields draft={draft} projects={projects} />
      {note && <p className="agent-hint">{note}</p>}
    </DialogShell>
  );
}

/** Asks before saving what the Agent offered in its Home Chat. */
export function HomeSuggestions({
  agentId,
  name,
  projects,
}: {
  agentId: string;
  name: string;
  projects?: Projects;
}) {
  const { memories, failure, change } = useAgentMemories(agentId);
  return (
    <>
      {failure && <FailureAlert size="compact" failure={failure} />}
      {memories
        .filter((memory) => memory.status === "suggested")
        .map((memory) => (
          <span key={memory.id} className="agent-home-suggestion">
            <span>
              {name} suggests remembering “{memory.text}” (
              {scopeName(memory.scope, projects)}).
            </span>
            <Button
              size="control"
              variant="secondary"
              onClick={() => void accept(change, memory.id)}
            >
              Save
            </Button>
            <Button
              size="control"
              variant="ghost"
              onClick={() => void decline(change, memory.id)}
            >
              Dismiss
            </Button>
          </span>
        ))}
    </>
  );
}
