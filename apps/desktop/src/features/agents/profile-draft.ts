import { useState } from "react";
import type { Agent, AgentChanges } from "@/features/agents/client";
import { useKept } from "@/features/discussions/kept";

/** A profile as the form holds it. */
export type Draft = ReturnType<typeof draftOfAgent>;

export const draftOfAgent = (agent: Agent | null) => ({
  name: agent?.name ?? "",
  handle: agent?.handle ?? "",
  avatar: agent?.avatar ?? "",
  description: agent?.description ?? "",
  instructions: agent?.instructions ?? "",
  preferences: agent?.preferences ?? "",
  harness: agent?.runs_with.harness ?? "claude-code",
  model: agent?.runs_with.model ?? null,
  advisers: agent?.advisers ?? [],
});

const TEXT_FIELDS = [
  "name",
  "handle",
  "avatar",
  "description",
  "instructions",
  "preferences",
] as const;

/** Only what differs from the saved profile, so a save overwrites nothing else. */
export function changesFrom(saved: Draft, draft: Draft): AgentChanges {
  const changes: AgentChanges = {};
  for (const field of TEXT_FIELDS)
    if (draft[field] !== saved[field]) changes[field] = draft[field];
  if (draft.harness !== saved.harness || draft.model !== saved.model)
    changes.runs_with = { harness: draft.harness, model: draft.model };
  if (draft.advisers.join() !== saved.advisers.join())
    changes.advisers = draft.advisers;
  return changes;
}

/** A whole saved profile, in the shape a kept version has. */
export function profileOf(agent: Agent): AgentChanges {
  const { harness, model, ...rest } = draftOfAgent(agent);
  return { ...rest, runs_with: { harness, model } };
}

/** A suggestion or an old version names only some fields, and may say null. */
type Loose = {
  [K in keyof AgentChanges]?: AgentChanges[K] | null | undefined;
};

/** The form fields a set of changes fills in. */
export function patchOf(changes: Loose | undefined): Partial<Draft> {
  if (!changes) return {};
  const patch: Partial<Draft> = {};
  for (const field of TEXT_FIELDS) {
    const value = changes[field];
    if (typeof value === "string") patch[field] = value;
  }
  if (changes.runs_with) {
    patch.harness = changes.runs_with.harness;
    patch.model = changes.runs_with.model;
  }
  if (changes.advisers) patch.advisers = changes.advisers;
  return patch;
}

const NOTHING: Partial<Draft> = {};

/**
 * What the person has typed over a saved profile, or over nothing for a new one.
 * Only the typed fields are held, so the rest follows what is saved elsewhere.
 * A saved Agent's unsaved edits are kept for the session.
 */
export function useProfileDraft(agent: Agent | null, initial?: AgentChanges) {
  const [own, setOwn] = useState(() => patchOf(initial));
  const [kept, setKept] = useKept(`agent:profile:${agent?.id ?? ""}`, NOTHING);
  const patch = agent ? kept : own;
  const setPatch = agent ? setKept : setOwn;
  // What a save answered stands until the next read brings it.
  const [answer, setAnswer] = useState<{ from: Agent; to: Agent } | null>(null);
  const saved = draftOfAgent(
    agent && answer?.from === agent ? answer.to : agent,
  );
  const draft = { ...saved, ...patch };
  const changes = changesFrom(saved, draft);
  return {
    draft,
    changes,
    dirty: Object.keys(changes).length > 0,
    set(edit: Partial<Draft>): AgentChanges {
      const next = { ...draft, ...edit };
      const differs = changesFrom(saved, next);
      setPatch(patchOf(differs));
      return differs;
    },
    reset() {
      setPatch({});
    },
    done(result: Agent) {
      if (agent) setAnswer({ from: agent, to: result });
      // `draft` is what this save sent. What was typed since stays.
      const since = (now: Partial<Draft>) =>
        patchOf(changesFrom(draft, { ...draft, ...now }));
      if (agent) setKept(since);
      else setOwn(since);
    },
  };
}
export type ProfileDraft = ReturnType<typeof useProfileDraft>;
