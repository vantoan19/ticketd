import { invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import { z } from "zod";
import type { AgentMemory as WireMemory } from "@/lib/api/bindings/AgentMemory";
import type { MemoryScope } from "@/lib/api/bindings/MemoryScope";
import type { NewAgentMemory } from "@/lib/api/bindings/NewAgentMemory";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { Project } from "@/lib/api/client";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import { useOnWorkspaceChange } from "@/lib/workspace-change";

export type { MemoryScope, NewAgentMemory };

const invoke: <T>(command: BridgeCommand, args?: InvokeArgs) => Promise<T> =
  tauriInvoke;

const scopeSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("all_projects") }),
  z.object({ kind: z.literal("project"), project_id: z.string() }),
]);
const memorySchema = z.object({
  id: z.string(),
  agent_id: z.string(),
  scope: scopeSchema.nullable(),
  text: z.string(),
  status: z.enum(["saved", "suggested", "conflicted"]),
  source: z.string().nullable(),
  created_at: z.string(),
  revision: z.string(),
  alternatives: z.array(
    z.object({ text: z.string(), scope: scopeSchema.nullable() }),
  ),
});
export type AgentMemory = ValidatedWire<typeof memorySchema, WireMemory>;

export const memoryClient = {
  async isolated(harness: string): Promise<boolean> {
    return z
      .boolean()
      .parse(await invoke("agent_memory_isolated", { harness }));
  },
  async list(agentId: string): Promise<AgentMemory[]> {
    return z
      .array(memorySchema)
      .parse(await invoke("agent_memory_list", { agentId }));
  },
  async save(agentId: string, memory: NewAgentMemory): Promise<void> {
    await invoke("agent_memory_save", { agentId, memory });
  },
  async edit(id: string, text: string, scope: MemoryScope): Promise<void> {
    await invoke("agent_memory_edit", { id, text, scope });
  },
  /** Returns what the memory was, for Undo. */
  async forget(id: string): Promise<AgentMemory> {
    return memorySchema.parse(await invoke("agent_memory_forget", { id }));
  },
  async accept(id: string): Promise<void> {
    await invoke("agent_memory_accept", { id });
  },
  async decline(id: string): Promise<void> {
    await invoke("agent_memory_decline", { id });
  },
};

export function scopeName(
  scope: MemoryScope | null,
  projects: readonly Project[] | undefined,
): string {
  if (!scope) return "Unknown Project";
  if (scope.kind === "all_projects") return "Across Projects";
  return (
    projects?.find((project) => project.id === scope.project_id)?.name ??
    "Project not on this computer"
  );
}

const NONE: AgentMemory[] = [];

/** One Agent's memories, reread after every change, and the failure of the last action. */
export function useAgentMemories(agentId: string) {
  const [read, setRead] = useState<AgentMemory[] | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const load = useCallback(() => {
    memoryClient
      .list(agentId)
      .then(setRead, (error: unknown) =>
        setFailure(describeFailure(error, "list the memories")),
      );
  }, [agentId]);
  useEffect(load, [load]);
  useOnWorkspaceChange(load);

  /** Runs one change, then rereads. Resolves to whether it succeeded. */
  const change = useCallback(
    async (action: () => Promise<unknown>, what: string) => {
      setFailure(null);
      try {
        await action();
        return true;
      } catch (error) {
        setFailure(describeFailure(error, what));
        return false;
      } finally {
        load();
      }
    },
    [load],
  );
  return { memories: read ?? NONE, loaded: read !== null, failure, change };
}
