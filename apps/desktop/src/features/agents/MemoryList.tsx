import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  memoryClient,
  scopeName,
  useAgentMemories,
  type AgentMemory,
} from "@/features/agents/memory";
import { MemoryForm } from "@/features/agents/MemoryForm";
import type { Project } from "@/lib/api/client";

type Props = {
  agentId: string;
  name: string;
  /** What the Agent runs with: some apps cannot keep a saved memory to one Agent. */
  harness: string;
  projects?: readonly Project[] | undefined;
};

/** What one Agent remembers: inspect, add, correct, forget. */
export function MemoryList({ agentId, name, harness, projects }: Props) {
  const { memories, failure, change } = useAgentMemories(agentId);
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [forgotten, setForgotten] = useState<AgentMemory | null>(null);
  const [asked, setAsked] = useState<{ harness: string; isolated: boolean }>();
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
    const scope = was.scope;
    void change(
      () =>
        memoryClient.save(agentId, {
          text: was.text,
          scope,
          source: was.source,
        }),
      "bring the memory back",
    ).then((restored) => restored && setForgotten(null));
  };

  return (
    <section className="agent-field" aria-label="Memories">
      <h3>Memories</h3>
      <p className="agent-hint">
        What {name} remembers. Saved memories sync to your desktops, where
        anyone with access to the sync folder can read them. Forgetting can’t
        remove earlier Chats or backups.
      </p>
      {asked?.harness === harness && !asked.isolated && (
        <p className="agent-hint">
          Not used with this app: it can’t keep memory to one Agent.
        </p>
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      <ul className="agent-memories">
        {memories.map((memory) => (
          <li key={memory.id}>
            {editing === memory.id ? (
              <MemoryForm
                projects={projects}
                initial={memory}
                onCancel={() => setEditing(null)}
                onSave={(text, scope) =>
                  void change(
                    () => memoryClient.edit(memory.id, text, scope),
                    "save the memory",
                  ).then((done) => done && setEditing(null))
                }
              />
            ) : (
              <>
                <p className="agent-memory-text">{memory.text}</p>
                <p className="agent-hint">
                  {scopeName(memory.scope, projects)}
                  {memory.status === "suggested" && " · Suggested, not saved"}
                </p>
                {memory.status === "conflicted" && (
                  <>
                    <p className="agent-hint">
                      Changed on two desktops. Not used until you choose.
                    </p>
                    {memory.alternatives.map(
                      ({ text, scope }, index) =>
                        scope && (
                          <div key={index} className="agent-home-actions">
                            <Button
                              size="sm"
                              variant="outline"
                              onClick={() =>
                                void change(
                                  () =>
                                    memoryClient.edit(memory.id, text, scope),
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
                  </>
                )}
                <div className="agent-home-actions">
                  {memory.status === "suggested" ? (
                    <Suggestion id={memory.id} change={change} />
                  ) : (
                    <>
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={() => setEditing(memory.id)}
                      >
                        Edit
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={() => forget(memory.id)}
                      >
                        Forget
                      </Button>
                    </>
                  )}
                </div>
              </>
            )}
          </li>
        ))}
      </ul>
      {forgotten && (
        <p className="agent-hint" role="status">
          Forgotten.{" "}
          <Button variant="link" size="sm" onClick={undo}>
            Undo
          </Button>
        </p>
      )}
      {adding ? (
        <MemoryForm
          projects={projects}
          onCancel={() => setAdding(false)}
          onSave={(text, scope) =>
            void change(
              () => memoryClient.save(agentId, { text, scope, source: null }),
              "save the memory",
            ).then((done) => done && setAdding(false))
          }
        />
      ) : (
        <div>
          <Button size="sm" variant="outline" onClick={() => setAdding(true)}>
            Add memory
          </Button>
        </div>
      )}
    </section>
  );
}

function Suggestion({
  id,
  change,
}: {
  id: string;
  change: ReturnType<typeof useAgentMemories>["change"];
}) {
  return (
    <>
      <Button
        size="sm"
        onClick={() =>
          void change(() => memoryClient.accept(id), "save the memory")
        }
      >
        Save
      </Button>
      <Button
        size="sm"
        variant="ghost"
        onClick={() =>
          void change(() => memoryClient.decline(id), "dismiss the suggestion")
        }
      >
        Dismiss
      </Button>
    </>
  );
}

/** Asks before saving what the Agent offered in its Home Chat. */
export function HomeSuggestions({
  agentId,
  name,
  projects,
}: Omit<Props, "harness">) {
  const { memories, failure, change } = useAgentMemories(agentId);
  return (
    <>
      {failure && <FailureAlert size="compact" failure={failure} />}
      {memories
        .filter((memory) => memory.status === "suggested")
        .map((memory) => (
          <span key={memory.id} className="agent-home-actions">
            <span>
              {name} suggests remembering “{memory.text}” (
              {scopeName(memory.scope, projects)}).
            </span>
            <Suggestion id={memory.id} change={change} />
          </span>
        ))}
    </>
  );
}
