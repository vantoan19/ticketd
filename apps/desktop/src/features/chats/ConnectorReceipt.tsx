import { m } from "motion/react";
import { useContext } from "react";
import { arrival, rowTokens, type RowTokens } from "@/components/ui/row-motion";
import { Button } from "@/components/ui/button";
import type { ConnectorChangeReceipt } from "@/features/chats/client";
import { ConnectorApprovalDetails } from "@/features/chats/ConnectorApprovalDetails";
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
import { ArrowUpRight, ExternalLink } from "@/lib/icons";
import { ConnectorNamesContext } from "./connector-names";
import { approvedNotionPageTitle } from "./model";

function OpenConnectorItem({
  change,
  target,
  compact = false,
}: {
  change: ConnectorCallSummary;
  target: string;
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
        aria-label={`Open ${target} in ${service}`}
        onClick={(event) => {
          if (!event.defaultPrevented) {
            event.preventDefault();
            openWebLink(link, { event, isAgentMessage: true });
          }
        }}
      >
        <span>{compact ? "Open" : `Open in ${service}`}</span>
        <ExternalLink data-icon="inline-end" aria-hidden />
      </a>
    </Button>
  );
}

export type ConnectorReceiptEntry = {
  id: string;
  change: ConnectorCallSummary;
  approvedInput?: ConnectorChangeReceipt["approved_input"];
  tool?: string;
};

function receiptCaption(
  { change, tool }: ConnectorReceiptEntry,
  service: string,
) {
  if (change.outcome !== "made" || !tool) return service;

  switch (`${change.connector}/${tool}`) {
    case "notion/notion-create-pages":
      return "New page in Notion";
    case "notion/notion-update-page":
      return "Page changed in Notion";
    case "notion/notion-create-comment":
      return "Comment added in Notion";
    case "linear/create_issue":
      return "New issue in Linear";
    case "linear/update_issue":
      return "Issue changed in Linear";
    case "linear/create_comment":
      return "Comment added in Linear";
    case "atlassian/createJiraIssue":
      return "New issue in Jira";
    case "atlassian/editJiraIssue":
      return "Issue changed in Jira";
    case "atlassian/transitionJiraIssue":
      return "Status changed in Jira";
    case "atlassian/addOrEditJiraIssueComment":
      return "Comment in Jira";
    case "atlassian/createConfluenceContent":
      return "New page in Confluence";
    case "atlassian/updateConfluenceContent":
      return "Page changed in Confluence";
    case "atlassian/createConfluenceComment":
      return "Comment added in Confluence";
    default:
      return service;
  }
}

function ConnectorReceiptRow({
  row,
  index,
  tokens,
}: {
  row: ConnectorReceiptEntry;
  index: number;
  tokens: RowTokens;
}) {
  const isNew = useArrived(row.id);
  const connectorNames = useContext(ConnectorNamesContext);
  const { change } = row;
  const target =
    approvedNotionPageTitle(change, row.approvedInput) || change.target;
  const made = change.outcome === "made";
  const service = connectorName(change.connector, connectorNames);
  return (
    <m.li
      className="chat-connector-receipt-row"
      data-not-made={made ? undefined : ""}
      {...(isNew && tokens.enter.duration > 0
        ? arrival(index + 1, { settle: "enter" }, tokens)
        : {})}
    >
      <ConnectorMark id={change.connector} />
      <div className="chat-connector-receipt-target">
        <span>{target}</span>
        <span className="chat-connector-receipt-caption">
          {target === change.target
            ? receiptCaption(row, service)
            : `New page · ${change.target}`}
        </span>
      </div>
      {made ? (
        <OpenConnectorItem change={change} target={target} compact />
      ) : (
        <span className="chat-connector-receipt-outcome">
          {change.outcome === "declined"
            ? "You declined it"
            : change.why || connectorOutcomeLabel(change.outcome)}
        </span>
      )}
    </m.li>
  );
}

export function ConnectorReceipt({
  id,
  rows,
}: {
  id: string;
  rows: readonly ConnectorReceiptEntry[];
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
        <h3 className="rich-chart-title font-medium">
          <ArrowUpRight size={16} aria-hidden />
          Outside ticketd
        </h3>
        <span className="chat-connector-receipt-caption">{caption}</span>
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
    <div id={id} className="chat-steplist" data-step-detail="">
      {receipt.approved_input && (
        <ConnectorApprovalDetails approval={receipt.approved_input} />
      )}
      <div className="rich-card-footer chat-connector-step-footer">
        <span className="rich-card-footer-note">
          {receipt.allowed_at
            ? `You allowed it at ${formatDateTime(receipt.allowed_at)}`
            : receipt.approved_input
              ? "Allowed in connector settings"
              : connectorOutcomeLabel(receipt.summary.outcome)}
        </span>
        <OpenConnectorItem
          change={receipt.summary}
          target={
            approvedNotionPageTitle(receipt.summary, receipt.approved_input) ||
            receipt.summary.target
          }
        />
      </div>
    </div>
  );
}
