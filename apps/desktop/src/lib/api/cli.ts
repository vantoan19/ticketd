import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { g, type Infer } from "@/lib/wire-guard";

/** A `ticketd` that comes first on PATH but is not this app's copy and does not match it. */
const otherCliSchema = lazySchema(() =>
  g.object({ path: g.string(), version: g.string().nullable() }),
);

const cliStatusSchema = lazySchema(() =>
  g.object({
    found: g.boolean(),
    on_path: g.boolean(),
    path: g.string().nullable(),
    version: g.string().nullable(),
    version_matches: g.boolean().nullable(),
    workspace_path: g.string().nullable(),
    workspace_matches: g.boolean().nullable(),
    app_version: g.string(),
    app_workspace_path: g.string().nullable(),
    suggested_directory: g.string(),
    bundled: g
      .object({
        platform: g.enum(["macos", "linux", "windows"]),
        installed: g.boolean(),
        needs_repair: g.boolean().optional(),
        in_the_way: otherCliSchema.nullable(),
      })
      .optional(),
  }),
);

const installationSchema = lazySchema(() =>
  g.object({
    /** `declined`: the administrator password was declined and nothing changed;
     * `directory` is then the folder that needs no password. */
    outcome: g.enum(["installed", "declined"]),
    directory: g.string(),
    next_step: g.enum(["add_to_path", "restart_terminals"]).nullable(),
  }),
);

export type CliStatus = Infer<typeof cliStatusSchema>;
export type OtherCli = Infer<typeof otherCliSchema>;
export type CliInstallation = Infer<typeof installationSchema>;

export const cliClient = {
  /** Looks for `ticketd` on the user's PATH and checks it against this app. */
  async check(refreshPath = false): Promise<CliStatus> {
    return cliStatusSchema.parse(
      await (refreshPath
        ? invoke("check_cli", { refreshPath })
        : invoke("check_cli")),
    );
  },
  /**
   * The one fix: links this app's `ticketd` where terminals find it and removes
   * `other`, the copy in the way. On macOS the system asks for the administrator
   * password once for both; Windows and Linux ask for nothing. Setup runs this, then installs the
   * agent skills, so a person is asked once.
   */
  async install(other: OtherCli | null = null): Promise<CliInstallation> {
    return installationSchema.parse(await invoke("install_cli", { other }));
  },
  /** After a declined password: a link in `~/.local/bin`, which needs none. */
  async installInUserBin(): Promise<CliInstallation> {
    return installationSchema.parse(await invoke("install_cli_in_user_bin"));
  },
};
