import { formatDay } from "@/lib/format";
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

const servicePages: Partial<Record<PluginConnector["id"], string>> = {
  linear: "https://linear.app",
  notion: "https://www.notion.so",
  atlassian: "https://home.atlassian.com",
};

/** Where "Open Notion" goes. A plugin does not say where its service lives. */
export function connectorPage({ id, account }: PluginConnector) {
  if (id === "github") return `https://${account?.details ?? "github.com"}`;
  return servicePages[id];
}

/** Who a person signs in as, workspace first: "Mori Studio · alex@mori.example". */
export function connectorAccount({
  account,
  host,
  plugin_name,
  server_name,
}: PluginConnector) {
  if (!account) return null;
  if (!plugin_name)
    return [account.details, account.name].filter(Boolean).join(" · ") || null;
  // A plugin that names no account reports its host or its server instead.
  return account.name === (host ?? server_name) ? null : account.name;
}

/** "Atlassian ended this sign-in on Dec 25", when the service said so. */
export function signInEnded({ id, name, sign_in_ended_at }: PluginConnector) {
  const service = id === "atlassian" ? "Atlassian" : name;
  return sign_in_ended_at
    ? `${service} ended this sign-in on ${formatDay(sign_in_ended_at)}.`
    : null;
}

/** The one secret a plugin asks for, inside a sentence: "token", "API key". */
export function secretName({ sign_in_fields }: PluginConnector) {
  const secrets = sign_in_fields?.filter(({ secret }) => secret);
  if (secrets?.length !== 1) return null;
  // "Token" reads "token", and "API key" stays as it is.
  return secrets[0]!.title.replace(/^[A-Z](?=[a-z])/, (first) =>
    first.toLowerCase(),
  );
}

/** "with an API key", "in your browser" */
export function signInMethod(connector: PluginConnector) {
  if (connector.uses_browser) return "in your browser";
  if (!connector.plugin_name) return "with an API key";
  const secret = secretName(connector);
  if (!secret) return "with the details you entered";
  return `with ${/^[aeiou]/i.test(secret) ? "an" : "a"} ${secret}`;
}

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
