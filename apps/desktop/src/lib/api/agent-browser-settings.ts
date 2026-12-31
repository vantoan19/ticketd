import { listen } from "@tauri-apps/api/event";
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import type { AgentBrowserSettings as WireAgentBrowserSettings } from "@/lib/api/bindings/AgentBrowserSettings";

const settingsSchema = lazySchema(() =>
  z.object({
    available: z.boolean(),
    on: z.boolean(),
    sites: z.array(
      z.object({
        origin: z.string(),
        may: z.enum(["look"]),
        pictures: z.boolean(),
      }),
    ),
    program: z.object({
      version: z.string(),
      size: z.number(),
      state: z.discriminatedUnion("state", [
        z.object({ state: z.literal("missing") }),
        z.object({
          state: z.literal("downloading"),
          done: z.number(),
          total: z.number(),
        }),
        z.object({ state: z.literal("checking") }),
        z.object({ state: z.literal("ready") }),
        z.object({ state: z.literal("failed"), why: z.string() }),
      ]),
    }),
  }),
);

/** Whether agents may use a browser on this computer, and on which sites. */
export type AgentBrowserSettings = ValidatedWire<
  typeof settingsSchema,
  WireAgentBrowserSettings
>;

export const AGENT_BROWSER_SETTINGS_EVENT = "agent-browser-settings-changed";

export const agentBrowserSettingsClient = {
  async read(): Promise<AgentBrowserSettings> {
    return settingsSchema.parse(await invoke("agent_browser_settings"));
  },
  async turn(on: boolean): Promise<AgentBrowserSettings> {
    return settingsSchema.parse(await invoke("agent_browser_turn", { on }));
  },
  /** Takes an allowed site back. */
  async forget(origin: string): Promise<AgentBrowserSettings> {
    return settingsSchema.parse(
      await invoke("agent_browser_forget", { origin }),
    );
  },
  async listen(
    handler: (settings: AgentBrowserSettings) => void,
  ): Promise<() => void> {
    try {
      return await listen<unknown>(AGENT_BROWSER_SETTINGS_EVENT, (event) => {
        const parsed = settingsSchema.safeParse(event.payload);
        if (parsed.success) handler(parsed.data);
      });
    } catch {
      return () => {};
    }
  },
};

export type AgentBrowserSettingsClient = typeof agentBrowserSettingsClient;
