import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { g, type Infer } from "@/lib/wire-guard";

const agentSkillSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    name: g.string(),
    path: g.string(),
    detected: g.boolean(),
    /** Null when the folder could not be read; `error` says why. */
    state: g
      .enum([
        "installed",
        "update_available",
        /** A newer ticketd wrote this copy; this build leaves it alone. */
        "newer",
        "not_installed",
        "edited",
        "other",
        "not_a_file",
      ])
      .nullable(),
    error: g.string().nullable(),
  }),
);

const installSchema = lazySchema(() =>
  g.object({ backup: g.string().nullable() }),
);

export type AgentSkill = Infer<typeof agentSkillSchema>;

export const agentSkillsClient = {
  /** The ticketd skill's state in each supported agent's per-user skills folder. */
  async list(): Promise<AgentSkill[]> {
    return g.array(agentSkillSchema).parse(await invoke("agent_skills"));
  },
  /** Installs or updates the skill; `replace` saves an edited copy as a backup first. */
  async install(agent: string, replace: boolean) {
    return installSchema.parse(
      await invoke("install_agent_skill", { agent, replace }),
    );
  },
};
