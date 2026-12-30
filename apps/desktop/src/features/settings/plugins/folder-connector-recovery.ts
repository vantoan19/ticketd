import { toFailure } from "@/lib/api/bridge-failure";
import { describeFailure } from "@/lib/api/describe-failure";
import type { PluginConnector } from "@/lib/api/plugins";

export function folderConnectorRecovery(connector: PluginConnector) {
  if (connector.plugin_changes_pending) return null;

  const {
    refresh_checking: checking,
    refresh_failure: failed,
    refresh_pending: pending,
    program_stopped: paused,
  } = connector;
  if (
    !checking &&
    (connector.status === "disconnected" ||
      connector.status === "sign_in_again" ||
      (!failed && !pending && !paused))
  )
    return null;

  const action = connector.program
    ? "start the plugin program"
    : "check the plugin’s tools";
  if (checking) {
    return {
      action,
      status: "Checking",
      message: connector.program
        ? "ticketd is checking the plugin program."
        : "ticketd is checking the plugin’s tools.",
      failure: null,
      retry: false,
    };
  }
  return {
    action,
    status: paused ? "Paused" : "Needs a check",
    message: paused
      ? "The program stopped repeatedly. ticketd waits for you to start it again."
      : connector.program
        ? "The plugin’s program couldn’t start."
        : "ticketd couldn’t check the plugin’s tools. Try again to use this connector.",
    retry: true,
    failure: failed ? describeFailure(toFailure(failed), action) : null,
  };
}
