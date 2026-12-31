import type { PluginConnector } from "@/lib/api/plugins";
import { isMacPlatform, isWindowsPlatform } from "@/lib/platform";

export const connectorStatusLabel = {
  disconnected: "Disconnected",
  connected: "Connected",
  session_only: "Connected for this session",
  sign_in_again: "Sign-in ended",
  keychain_locked: "Keychain locked",
  unavailable: "Keychain unavailable",
} satisfies Record<PluginConnector["status"], string>;

// Linux can keep a sign-in in memory if no keychain is available.
function keychainFallback() {
  return isMacPlatform() || isWindowsPlatform()
    ? ""
    : ", or until ticketd closes if there’s no keychain";
}

export function keychainLocation() {
  return `in this computer’s keychain${keychainFallback()}`;
}

export function signInStorage() {
  return `In its keychain${keychainFallback()}. It never syncs, and agents never see it.`;
}
