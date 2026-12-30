import { toFailure } from "@/lib/api/bridge-failure";
import { describeFailure } from "@/lib/api/describe-failure";
import type { PluginConnector } from "@/lib/api/plugins";

export function folderConnectorRecovery(connector: PluginConnector) {
  if (
    connector.plugin_changes_pending ||
    connector.status === "disconnected" ||
    connector.status === "sign_in_again"
  )
    return null;

  const {
    refresh_failure: failed,
    refresh_pending: pending,
    program_stopped: paused,
  } = connector;
  if (!failed && !pending && !paused) return null;

  const action = connector.program
    ? "start the plugin program"
    : "check the plugin’s tools";
  return {
    action,
    status: paused ? "Paused" : "Needs a check",
    message: paused
      ? "The program stopped repeatedly. ticketd waits for you to start it again."
      : connector.program
        ? "The plugin’s program couldn’t start."
        : "ticketd couldn’t check the plugin’s tools. Try again to use this connector.",
    failure: failed ? describeFailure(toFailure(failed), action) : null,
  };
}
