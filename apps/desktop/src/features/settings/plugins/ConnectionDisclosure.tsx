import type { ReactNode, RefObject } from "react";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import type { PluginConnector } from "@/lib/api/plugins";
import { signInStorage } from "./connector-status";

export function ConnectionDisclosure({
  connector,
  consentRef,
  browser = false,
  opens = connector.plugin_name
    ? "What your sign-in opens"
    : "Agents can open whatever you can",
  storageHeading = connector.plugin_name
    ? "Where the sign-in stays"
    : "The sign-in stays on this computer",
  storage = signInStorage(),
}: {
  connector: PluginConnector;
  consentRef?: RefObject<HTMLUListElement | null>;
  browser?: boolean;
  opens?: string;
  storageHeading?: string;
  storage?: string;
}) {
  const hosted = connector.plugin_name && !connector.program;
  const retainsToolChoices =
    !connector.plugin_name && connector.status === "sign_in_again";
  let asks = connector.asks;
  if (connector.status === "sign_in_again") {
    if (hosted && (connector.uses_browser || browser)) {
      asks +=
        " Signing in again clears tool approvals and Automation approvals on this computer.";
    } else if (hosted) {
      asks +=
        " If the service asks you to sign in through your browser, signing in clears tool approvals and Automation approvals on this computer.";
    } else if (!retainsToolChoices) {
      asks += " Signing in again keeps your tool choices.";
    }
  }
  return (
    <ul
      ref={consentRef}
      className="plugins-consent plugins-access"
      aria-label="Before you connect"
      role="list"
      tabIndex={-1}
    >
      <Disclosure icon="UserRound" heading={opens}>
        {connector.opens}
      </Disclosure>
      <Disclosure
        icon="Eye"
        heading={
          retainsToolChoices
            ? "Read tools"
            : connector.plugin_name
              ? "Agents can read"
              : "In your Chats, agents read without asking"
        }
      >
        {connector.reads}
      </Disclosure>
      {retainsToolChoices ? (
        <RetainedToolChoices />
      ) : (
        <Disclosure
          icon="Hand"
          heading={
            connector.plugin_name
              ? "Agents ask first"
              : "They ask before they send or change anything"
          }
        >
          {asks}
        </Disclosure>
      )}
      <Disclosure icon="KeyRound" heading={storageHeading}>
        {storage}
      </Disclosure>
    </ul>
  );
}

function RetainedToolChoices() {
  return (
    <Disclosure icon="CircleDot" heading="Your tool choices stay in effect">
      Your Allow, Ask and Block choices still apply to unchanged tools. New and
      changed tools stay blocked until you choose.
    </Disclosure>
  );
}

export function Disclosure({
  icon,
  heading,
  children,
}: {
  icon: DesktopIconName;
  heading: string;
  children: ReactNode;
}) {
  return (
    <li>
      <DesktopIcon name={icon} size={16} />
      <div className="min-w-0 wrap-anywhere">
        <strong className="block font-medium">{heading}</strong>
        <div className="text-pretty text-muted-foreground">{children}</div>
      </div>
    </li>
  );
}
