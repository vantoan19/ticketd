import { ExternalLink, Plug } from "lucide-react";
import { useContext } from "react";
import { Button } from "@/components/ui/button";
import type { ConnectorChangeReceipt } from "@/features/chats/client";
import { ConnectorApprovalDetails } from "@/features/chats/ConnectorApprovalDetails";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";
import {
  isHttpWebUrl,
  useWebLinkNavigation,
} from "@/features/tabs/web-link-routing";
import {
  connectorName,
  connectorOutcomeLabel,
  type ConnectorCallSummary,
} from "@/lib/api/connector-call";
import { formatDateTime, plural } from "@/lib/format";
import { ConnectorNamesContext } from "./connector-names";

function OpenConnectorItem({
  change,
  compact = false,
}: {
  change: ConnectorCallSummary;
  compact?: boolean;
}) {
  const { openWebLink } = useWebLinkNavigation();
  const connectorNames = useContext(ConnectorNamesContext);
  const link = change.link;
  if (change.outcome !== "made" || !link || !isHttpWebUrl(link)) return null;
  const service = connectorName(change.connector, connectorNames);
  return (
    <Button asChild variant="link" size="inline">
      <a
        href={link}
        aria-label={`Open ${change.target} in ${service}`}
        onClick={(event) => {
          if (!event.defaultPrevented) {
            event.preventDefault();
            openWebLink(link, { event, isAgentMessage: true });
          }
        }}
      >
        {compact ? "Open" : `Open in ${service}`}
        <ExternalLink aria-hidden />
      </a>
    </Button>
  );
}

export function ConnectorReceipt({
  changes,
}: {
  changes: readonly ConnectorCallSummary[];
}) {
  const connectorNames = useContext(ConnectorNamesContext);
  if (!changes.length) return null;
  const made = changes.filter((change) => change.outcome === "made").length;
  const unclear = changes.filter(
    (change) => change.outcome === "not_confirmed",
  ).length;
  const notMade = changes.length - made - unclear;
  const caption = [
    made > 0 && `${plural(made, "change")} made`,
    notMade > 0 && `${notMade} not made`,
    unclear > 0 && `${unclear} not confirmed`,
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <section
      className="rich-card chat-connector-receipt"
      aria-label="Outside ticketd"
    >
      <div className="rich-card-head">
        <h3 className="rich-chart-title text-sm font-medium">
          <Plug size={16} aria-hidden />
          Outside ticketd
        </h3>
        <span className="chat-fine">{caption}</span>
      </div>
      <ul className="chat-connector-receipt-list">
        {changes.map((change, index) => (
          <li key={index} className="chat-connector-receipt-row">
            <ConnectorMark id={change.connector} />
            <div className="chat-connector-receipt-target">
              <div>{change.target}</div>
              <div className="chat-fine">
                {connectorName(change.connector, connectorNames)}
              </div>
            </div>
            {change.outcome === "made" ? (
              <OpenConnectorItem change={change} compact />
            ) : (
              <div className="chat-fine">
                {change.outcome === "declined"
                  ? "You declined it"
                  : connectorOutcomeLabel(change.outcome)}
              </div>
            )}
            {change.why && change.outcome !== "declined" && (
              <p className="chat-connector-receipt-reason chat-fine">
                {change.why}
              </p>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

export function ConnectorStepDetails({
  id,
  receipt,
}: {
  id: string;
  receipt: ConnectorChangeReceipt;
}) {
  return (
    <div id={id} className="chat-step-detail">
      {receipt.approved_input && (
        <ConnectorApprovalDetails approval={receipt.approved_input} />
      )}
      <div className="rich-card-footer">
        <span className="rich-card-footer-note">
          {receipt.allowed_at
            ? `You allowed it at ${formatDateTime(receipt.allowed_at)}`
            : receipt.approved_input
              ? "Allowed in connector settings"
              : connectorOutcomeLabel(receipt.summary.outcome)}
        </span>
        <OpenConnectorItem change={receipt.summary} />
      </div>
    </div>
  );
}
