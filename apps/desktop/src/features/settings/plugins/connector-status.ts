import type { PluginConnector } from "@/lib/api/plugins";

export const connectorStatusLabel = {
  disconnected: "Disconnected",
  connected: "Connected",
  session_only: "Connected for this session",
  sign_in_again: "Sign-in ended",
  keychain_locked: "Keychain locked",
  unavailable: "Keychain unavailable",
} satisfies Record<PluginConnector["status"], string>;
