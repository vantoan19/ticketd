import { toFailure } from "@/lib/api/bridge-failure";
import { describeFailure } from "@/lib/api/describe-failure";
import type { PluginConnector } from "@/lib/api/plugins";

/** What to install when a command isn't on this computer. */
export function missingProgram(command: string) {
  const program = command
    .split(/[\\/]/)
    .at(-1)!
    .replace(/\.(cmd|exe)$/i, "");
  const node = ["node", "npm", "npx"].includes(program.toLowerCase());
  return `ticketd can’t find “${program}”, which its program needs. Install ${node ? "Node.js" : "it"}, then try again.`;
}

/** The program itself can't run, so nothing the plugin brings works. */
export function programCannotStart({
  program,
  refresh_failure: failed,
}: PluginConnector) {
  return (
    Boolean(program) &&
    (failed?.code === "program_not_found" ||
      failed?.code === "program_unavailable")
  );
}

export function folderConnectorRecovery(connector: PluginConnector) {
  if (connector.plugin_changes_pending) return null;

  const {
    refresh_checking: checking,
    refresh_failure: failed,
    refresh_pending: pending,
    program_stopped: paused,
    program,
  } = connector;
  if (
    !checking &&
    (connector.status === "disconnected" ||
      connector.status === "sign_in_again" ||
      (!failed && !pending && !paused))
  )
    return null;

  const action = program
    ? "start the plugin program"
    : "check the plugin’s tools";
  if (checking) {
    return {
      action,
      status: "Checking",
      message: program
        ? "ticketd is checking the plugin program."
        : "ticketd is checking the plugin’s tools.",
      failure: null,
      retry: false,
    };
  }
  if (paused || failed?.code === "extension_crash_limit")
    return {
      action,
      status: "Stopped",
      message:
        "Its program crashed five times in three minutes. ticketd doesn’t start it again until you do.",
      failure: null,
      retry: true,
    };
  if (program && failed?.code === "program_not_found")
    return {
      action,
      status: "Doesn’t start",
      message: missingProgram(program.command),
      failure: null,
      retry: true,
    };
  if (program && failed?.code === "program_unavailable")
    return {
      action,
      status: "Doesn’t start",
      message:
        "Its program couldn’t start. Check its command and working folder, then try again.",
      failure: null,
      retry: true,
    };
  return {
    action,
    status: "Needs a check",
    message: `ticketd couldn’t check the plugin’s ${program ? "program" : "tools"}. Try again to use this connector.`,
    failure: failed ? describeFailure(toFailure(failed), action) : null,
    retry: true,
  };
}
