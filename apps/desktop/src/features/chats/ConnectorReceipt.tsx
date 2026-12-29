import { ExternalLink, Plug } from "lucide-react";
import { m } from "motion/react";
import { useContext } from "react";
import { arrival, rowTokens, type RowTokens } from "@/components/ui/row-motion";
import { Button } from "@/components/ui/button";
import type { ConnectorChangeReceipt } from "@/features/chats/client";
import { ConnectorApprovalDetails } from "@/features/chats/ConnectorApprovalDetails";
import type { Turn } from "@/features/chats/model";
import { useArrived } from "@/features/chats/use-arrivals";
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

type ReceiptRow = { id: string; change: ConnectorCallSummary };

/** The separate arrival keys become known only when the receipt can be shown. */
export function connectorReceipt(turn: Turn) {
  if (turn.live) return null;
  const rows = turn.rows.flatMap((row): ReceiptRow[] => {
    const receipt = row.kind === "step" ? row.step.ticketd?.[0]?.receipt : null;
    return receipt
      ? [{ id: `connector-receipt-row:${row.key}`, change: receipt.summary }]
      : [];
  });
  return rows.length ? { id: `connector-receipt:${turn.key}`, rows } : null;
}

function ConnectorReceiptRow({
  row,
  index,
  tokens,
}: {
  row: ReceiptRow;
  index: number;
  tokens: RowTokens;
}) {
  const isNew = useArrived(row.id);
  const connectorNames = useContext(ConnectorNamesContext);
  const { change } = row;
  return (
    <m.li
      className="chat-connector-receipt-row"
      {...(isNew && tokens.enter.duration > 0
        ? arrival(index + 1, { settle: "enter" }, tokens)
        : {})}
    >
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
        <p className="chat-connector-receipt-reason chat-fine">{change.why}</p>
      )}
    </m.li>
  );
}

export function ConnectorReceipt({
  id,
  rows,
}: {
  id: string;
  rows: readonly ReceiptRow[];
}) {
  const isNew = useArrived(id);
  const tokens = rowTokens();
  const made = rows.filter(({ change }) => change.outcome === "made").length;
  const unclear = rows.filter(
    ({ change }) => change.outcome === "not_confirmed",
  ).length;
  const notMade = rows.length - made - unclear;
  const caption = [
    made > 0 && `${plural(made, "change")} made`,
    notMade > 0 && `${notMade} not made`,
    unclear > 0 && `${unclear} not confirmed`,
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <m.section
      className="rich-card chat-connector-receipt"
      aria-label="Outside ticketd"
      {...(isNew && tokens.enter.duration > 0
        ? arrival(0, { settle: "enter" }, tokens)
        : {})}
    >
      <div className="rich-card-head">
        <h3 className="rich-chart-title text-sm font-medium">
          <Plug size={16} aria-hidden />
          Outside ticketd
        </h3>
        <span className="chat-fine">{caption}</span>
      </div>
      <ul className="chat-connector-receipt-list">
        {rows.map((row, index) => (
          <ConnectorReceiptRow
            key={row.id}
            row={row}
            index={index}
            tokens={tokens}
          />
        ))}
      </ul>
    </m.section>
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
