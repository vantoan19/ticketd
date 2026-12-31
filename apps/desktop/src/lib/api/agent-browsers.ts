import { Channel, invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { z } from "zod";
import { invoke, toFailure } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { ValidatedWire } from "@/lib/api/validated-wire";
import type { AgentBrowser as WireAgentBrowser } from "@/lib/api/bindings/AgentBrowser";
import type { AgentBrowserControl } from "@/lib/api/bindings/AgentBrowserControl";
import type { AgentBrowserInput } from "@/lib/api/bindings/AgentBrowserInput";
import type { AgentBrowserPicture as WirePicture } from "@/lib/api/bindings/AgentBrowserPicture";

const endedSchema = lazySchema(() =>
  z.enum([
    "closed",
    "stopped",
    "turn_over",
    "unused",
    "locked",
    "quitting",
    "not_allowed",
    "site_changed",
    "failed",
    "not_opened",
  ]),
);

const browserSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    chat: z.string(),
    agent: z.string().nullable(),
    stage: z.union([
      z.enum(["queued", "opening", "open"]),
      z.object({ ended: endedSchema }),
    ]),
    address: z.string(),
    title: z.string(),
    build: z.string().nullable(),
    purpose: z.string(),
    record: z.string().nullable(),
    read_only: z.boolean(),
    doing: z.string().nullable(),
    holder: z.enum(["agent", "nobody", "person"]),
    returning: z.boolean(),
    number: z.number(),
    closes_at: z.number().nullable(),
    question: z.object({ kind: z.string(), words: z.string() }).nullable(),
    live: z.boolean(),
  }),
);

const browsersSchema = lazySchema(() => z.array(browserSchema));

const askedSchema = lazySchema(() => z.array(z.string()));

const pictureSchema = lazySchema(() =>
  z.object({ number: z.number(), jpeg: z.string().nullable() }),
);

export type AgentBrowser = ValidatedWire<
  typeof browserSchema,
  WireAgentBrowser
>;
export type AgentBrowserPicture = ValidatedWire<
  typeof pictureSchema,
  WirePicture
>;

export const AGENT_BROWSERS_EVENT = "agent-browsers-changed";

export interface AgentBrowserClient {
  /** Every open browser and the last few that ended. */
  list: () => Promise<AgentBrowser[]>;
  /** The whole new list after each change. */
  listen: (handler: (browsers: AgentBrowser[]) => void) => Promise<() => void>;
  /** The pictures that an open question asks to keep, as PNG in base64. */
  askedPictures: (request: string) => Promise<string[]>;
  /** Resolves when the browser is gone or the viewer was closed. */
  watch: (params: {
    id: string;
    viewer: string;
    onPicture: (picture: AgentBrowserPicture) => void;
  }) => Promise<void>;
  /** The picture is on the screen; only then does the next one come. */
  drawn: (viewer: string, number: number) => Promise<void>;
  unwatch: (viewer: string) => Promise<void>;
  control: (id: string, control: AgentBrowserControl) => Promise<void>;
  input: (
    id: string,
    number: number,
    input: AgentBrowserInput,
  ) => Promise<void>;
}

export const agentBrowserClient: AgentBrowserClient = {
  async list() {
    return browsersSchema.parse(await invoke("agent_browsers"));
  },
  async listen(handler) {
    return listen<unknown>(AGENT_BROWSERS_EVENT, ({ payload }) => {
      const parsed = browsersSchema.safeParse(payload);
      if (parsed.success) handler(parsed.data);
    });
  },
  async askedPictures(request) {
    return askedSchema.parse(
      await invoke("agent_browser_asked_pictures", { request }),
    );
  },
  async watch({ id, viewer, onPicture }) {
    const channel = new Channel<unknown>();
    channel.onmessage = (message) => {
      const parsed = pictureSchema.safeParse(message);
      if (parsed.success) onPicture(parsed.data);
    };
    await invoke("agent_browser_watch", { id, viewer, onPicture: channel });
  },
  async drawn(viewer, number) {
    await invoke("agent_browser_drawn", { viewer, number });
  },
  async unwatch(viewer) {
    await invoke("agent_browser_unwatch", { viewer });
  },
  async control(id, control) {
    await invoke("agent_browser_control", { id, control });
  },
  async input(id, number, input) {
    try {
      await tauriInvoke("agent_browser_input", { id, number, input });
    } catch (reason) {
      // Normal for what was on its way when the page was handed back. Read
      // here: a BridgeFailure keeps only the codes of the core.
      if ((reason as { code?: unknown }).code === "not_yours") return;
      throw toFailure(reason);
    }
  },
};
