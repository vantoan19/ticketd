import { invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";
import { g } from "@/lib/wire-guard";
import type { Agent as WireAgent } from "@/lib/api/bindings/Agent";
import type { AgentChanges } from "@/lib/api/bindings/AgentChanges";
import type { AgentChats as WireChats } from "@/lib/api/bindings/AgentChats";
import type { AgentHome as WireHome } from "@/lib/api/bindings/AgentHome";
import type { AgentSaved as WireSaved } from "@/lib/api/bindings/AgentSaved";
import type { AgentTemplate as WireTemplate } from "@/lib/api/bindings/AgentTemplate";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import type { ValidatedWire } from "@/lib/api/validated-wire";

export type { AgentChanges };

const invoke: <T>(command: BridgeCommand, args?: InvokeArgs) => Promise<T> =
  tauriInvoke;

const agentSchema = g.object({
  id: g.string(),
  name: g.string(),
  handle: g.string(),
  handle_ambiguous: g.boolean(),
  avatar: g.string(),
  description: g.string(),
  instructions: g.string(),
  preferences: g.string(),
  runs_with: g.object({
    harness: g.string().min(1),
    model: g.string().nullable(),
  }),
  advisers: g.array(g.string()),
});
export type Agent = ValidatedWire<typeof agentSchema, WireAgent>;

const savedSchema = g.object({
  agent: agentSchema,
  automations: g.array(g.string()),
  unattended_kept: g.string().nullable(),
});
export type AgentSaved = ValidatedWire<typeof savedSchema, WireSaved>;

const homeSchema = g.object({
  chat_id: g.string().nullable(),
  chat_harness: g.string().nullable(),
  earlier_chat_ids: g.array(g.string()),
});
export type AgentHome = ValidatedWire<typeof homeSchema, WireHome>;

const chatsSchema = g.object({
  agent_id: g.string(),
  name: g.string(),
  harness: g.string(),
  chat_ids: g.array(g.string()),
  responsible_for: g.array(g.string()),
});
export type AgentChats = ValidatedWire<typeof chatsSchema, WireChats>;

const templateSchema = g.object({
  id: g.string(),
  profile: g.object({
    name: g.string().optional(),
    avatar: g.string().optional(),
    description: g.string().optional(),
    instructions: g.string().optional(),
  }),
});
export type AgentTemplate = ValidatedWire<typeof templateSchema, WireTemplate>;

export const agentsClient = {
  /** The saved Agents that have a Chat on this computer. */
  async chats(): Promise<AgentChats[]> {
    return g.array(chatsSchema).parse(await invoke("agent_chats"));
  },
  async templates(): Promise<AgentTemplate[]> {
    return g.array(templateSchema).parse(await invoke("agent_templates"));
  },
  async list(): Promise<Agent[]> {
    return g.array(agentSchema).parse(await invoke("agent_list"));
  },
  async create(changes: AgentChanges): Promise<AgentSaved> {
    return savedSchema.parse(await invoke("agent_create", { changes }));
  },
  async update(id: string, changes: AgentChanges): Promise<AgentSaved> {
    return savedSchema.parse(await invoke("agent_update", { id, changes }));
  },
  async home(id: string): Promise<AgentHome> {
    return homeSchema.parse(await invoke("agent_home", { id }));
  },
  /** The names of the Automations that run the Agent. */
  async automations(id: string): Promise<string[]> {
    const { automationsClient } =
      await import("@/features/automations/client-entry");
    const agents = await automationsClient.agents();
    return agents.find((agent) => agent.id === id)?.used_by ?? [];
  },
};
