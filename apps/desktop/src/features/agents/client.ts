import { invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";
import { z } from "zod";
import { automationsClient } from "@/features/automations/client";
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

const agentSchema = z.object({
  id: z.string(),
  name: z.string(),
  handle: z.string(),
  handle_ambiguous: z.boolean(),
  avatar: z.string(),
  description: z.string(),
  instructions: z.string(),
  preferences: z.string(),
  runs_with: z.object({
    harness: z.string().min(1),
    model: z.string().nullable(),
  }),
  advisers: z.array(z.string()),
});
export type Agent = ValidatedWire<typeof agentSchema, WireAgent>;

const savedSchema = z.object({
  agent: agentSchema,
  automations: z.array(z.string()),
  unattended_kept: z.string().nullable(),
});
export type AgentSaved = ValidatedWire<typeof savedSchema, WireSaved>;

const homeSchema = z.object({
  chat_id: z.string().nullable(),
  chat_harness: z.string().nullable(),
  earlier_chat_ids: z.array(z.string()),
});
export type AgentHome = ValidatedWire<typeof homeSchema, WireHome>;

const chatsSchema = z.object({
  agent_id: z.string(),
  name: z.string(),
  harness: z.string(),
  chat_ids: z.array(z.string()),
});
export type AgentChats = ValidatedWire<typeof chatsSchema, WireChats>;

const templateSchema = z.object({
  id: z.string(),
  profile: z.object({
    name: z.string().optional(),
    avatar: z.string().optional(),
    description: z.string().optional(),
    instructions: z.string().optional(),
  }),
});
export type AgentTemplate = ValidatedWire<typeof templateSchema, WireTemplate>;

export const agentsClient = {
  /** The saved Agents that have a Chat on this computer. */
  async chats(): Promise<AgentChats[]> {
    return z.array(chatsSchema).parse(await invoke("agent_chats"));
  },
  async templates(): Promise<AgentTemplate[]> {
    return z.array(templateSchema).parse(await invoke("agent_templates"));
  },
  async list(): Promise<Agent[]> {
    return z.array(agentSchema).parse(await invoke("agent_list"));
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
    const agents = await automationsClient.agents();
    return agents.find((agent) => agent.id === id)?.used_by ?? [];
  },
};
