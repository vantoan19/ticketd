import { m } from "motion/react";
import { useContext } from "react";
import { arrival, rowTokens, type RowTokens } from "@/components/ui/row-motion";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type {
  ConnectorChangeReceipt,
  TicketdCall,
} from "@/features/chats/client";
import { ConnectorApprovalDetails } from "@/features/chats/ConnectorApprovalDetails";
import { useArrived } from "@/features/chats/use-arrivals";
import { connectorPage } from "@/features/settings/plugins/connector-status";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";
import {
  isHttpWebUrl,
  useWebLinkNavigation,
} from "@/features/tabs/web-link-routing";
import {
  connectorOutcomeLabel,
  type ConnectorCallSummary,
} from "@/lib/api/connector-call";
import type { PluginConnector } from "@/lib/api/plugins";
import { formatDateTime, formatTime, plural } from "@/lib/format";
import { ArrowUpRight } from "@/lib/icons";
import { ConnectorNamesContext } from "./connector-names";
import { ConnectorNote } from "./ConnectorNote";
import {
  blockedInSettings,
  placeAddress,
  serviceName,
} from "./connector-steps";
import { connectorAction } from "./model";

type Change = {
  /** What the receipt says once it is made. */
  made: string;
  /** After "Did Linear …" while nobody knows. */
  asked: string;
};

const CHANGES: Record<string, Change> = {
  "notion/notion-create-pages": {
    made: "New page in Notion",
    asked: "create the page",
  },
  "notion/notion-update-page": {
    made: "Page changed in Notion",
    asked: "change the page",
  },
  "notion/notion-create-comment": {
    made: "Comment added in Notion",
    asked: "add the comment",
  },
  "linear/create_issue": {
    made: "New issue in Linear",
    asked: "create the issue",
  },
  "linear/update_issue": {
    made: "Issue changed in Linear",
    asked: "change the issue",
  },
  "linear/create_comment": {
    made: "Comment added in Linear",
    asked: "add the comment",
  },
  "linear/CreateIssue": {
    made: "New issue in Linear",
    asked: "create the issue",
  },
  "linear/UpdateIssue": {
    made: "Issue changed in Linear",
    asked: "change the issue",
  },
  "linear/PostComment": {
    made: "Comment added in Linear",
    asked: "add the comment",
  },
  "atlassian/createJiraIssue": {
    made: "New issue in Jira",
    asked: "create the issue",
  },
  "atlassian/editJiraIssue": {
    made: "Issue changed in Jira",
    asked: "change the issue",
  },
  "atlassian/transitionJiraIssue": {
    made: "Status changed in Jira",
    asked: "change the status",
  },
  "atlassian/addOrEditJiraIssueComment": {
    made: "Comment in Jira",
    asked: "save the comment",
  },
  "atlassian/createConfluenceContent": {
    made: "New page in Confluence",
    asked: "create the page",
  },
  "atlassian/updateConfluenceContent": {
    made: "Page changed in Confluence",
    asked: "change the page",
  },
  "atlassian/createConfluenceComment": {
    made: "Comment added in Confluence",
    asked: "add the comment",
  },
};

export type ConnectorReceiptEntry = {
  id: string;
  call: TicketdCall;
  receipt: ConnectorChangeReceipt;
};

/** "at 10:12 AM", or the whole date once that day is over. */
function clock(timestamp: string) {
  const time = new Date(timestamp);
  return time.toDateString() === new Date().toDateString()
    ? `at ${formatTime(time)}`
    : `on ${formatDateTime(timestamp)}`;
}

const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** A title reads without its quotes where it stands alone. */
const alone = (target: string) => target.replace(/^“(.*)”$/s, "$1");

function ServiceLink({
  href,
  label,
  outline = false,
  children,
}: {
  href: string;
  label?: string;
  outline?: boolean;
  children: string;
}) {
  const { openWebLink } = useWebLinkNavigation();
  return (
    <Button
      asChild
      variant={outline ? "outline" : "link"}
      size={outline ? "compact" : "inline"}
    >
      <a
        href={href}
        aria-label={label}
        onClick={(event) => {
          if (!event.defaultPrevented) {
            event.preventDefault();
            openWebLink(href, { event, isAgentMessage: true });
          }
        }}
      >
        <span>{children}</span>
        <DesktopIcon name="ExternalLink" size={14} data-icon="inline-end" />
      </a>
    </Button>
  );
}

function OpenConnectorItem({
  change,
  compact = false,
}: {
  change: ConnectorCallSummary;
  compact?: boolean;
}) {
  const names = useContext(ConnectorNamesContext);
  const { link, outcome, target } = change;
  if (outcome !== "made" || !link || !isHttpWebUrl(link)) return null;
  const service = serviceName(change.connector, names);
  return (
    <ServiceLink href={link} label={`Open ${alone(target)} in ${service}`}>
      {compact ? "Open" : `Open in ${service}`}
    </ServiceLink>
  );
}

function receiptOutcome(change: ConnectorCallSummary) {
  if (change.outcome === "declined") return "You declined it";
  if (blockedInSettings(change)) return "Blocked in Settings";
  // The note above the reply already says why.
  if (change.outcome === "not_confirmed") return "Not confirmed";
  return change.why || connectorOutcomeLabel(change.outcome);
}

function ConnectorReceiptRow({
  row: { id, call, receipt },
  index,
  tokens,
}: {
  row: ConnectorReceiptEntry;
  index: number;
  tokens: RowTokens;
}) {
  const isNew = useArrived(id);
  const names = useContext(ConnectorNamesContext);
  const change = receipt.summary;
  const made = change.outcome === "made";
  const known = made
    ? CHANGES[`${change.connector}/${call.connector_tool}`]
    : undefined;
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
        <span>
          {known ? alone(change.target) : connectorAction(call, made ? 1 : 2)}
        </span>
        <span className="chat-connector-receipt-caption">
          {known?.made ?? sentence(serviceName(change.connector, names))}
        </span>
      </div>
      {made ? (
        <OpenConnectorItem change={change} compact />
      ) : (
        <span className="chat-connector-receipt-outcome">
          {receiptOutcome(change)}
        </span>
      )}
    </m.li>
  );
}

/** The nearest page that can show whether a change was made. */
function checkAddress({ connector, link }: ConnectorCallSummary, place = "") {
  const address =
    link ??
    placeAddress(place) ??
    // Atlassian's page is neither Jira nor Confluence, and GitHub's depends on the account.
    (connector === "linear" || connector === "notion"
      ? connectorPage({ id: connector, account: null } as PluginConnector)
      : undefined);
  return address && isHttpWebUrl(address) ? address : undefined;
}

const unconfirmed = ({ receipt }: ConnectorReceiptEntry) =>
  receipt.summary.outcome === "not_confirmed";

/** A change the service never confirmed asks the person to look before anything else. */
export function UnconfirmedChanges({
  rows,
}: {
  rows: readonly ConnectorReceiptEntry[];
}) {
  const names = useContext(ConnectorNamesContext);
  return rows.filter(unconfirmed).map(({ id, call, receipt }) => {
    const { connector, target, why } = receipt.summary;
    const known = CHANGES[`${connector}/${call.connector_tool}`];
    const service =
      known?.made.split(" in ").at(-1) ?? serviceName(connector, names);
    const address = checkAddress(
      receipt.summary,
      receipt.approved_input?.place,
    );
    const look = call.verb === "create" ? "Look for" : "Check";
    return (
      <ConnectorNote
        key={id}
        connector={connector}
        title={`Did ${service} ${known?.asked ?? "make the change"}?`}
        action={
          address
            ? () => (
                <ServiceLink href={address} outline>
                  {`Check in ${service}`}
                </ServiceLink>
              )
            : undefined
        }
      >
        {sentence(service)}{" "}
        {why?.includes("five minutes")
          ? "stopped answering."
          : "didn’t confirm this change."}{" "}
        ticketd won’t send it again by itself.
        {!address &&
          (known
            ? ` ${look} ${target} in ${service}.`
            : " Check there before you ask again.")}
      </ConnectorNote>
    );
  });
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
  // Changes nobody confirmed have their own notes, which already say all of it.
  if (rows.every(unconfirmed)) return null;
  const made = rows.filter(
    ({ receipt }) => receipt.summary.outcome === "made",
  ).length;
  const unclear = rows.filter(unconfirmed).length;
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

/** What a connector Step sent, or why it did not go through. */
export function ConnectorStepDetails({
  id,
  call,
  result,
}: {
  id: string;
  call: TicketdCall;
  result?: string | null | undefined;
}) {
  const { receipt, limit } = call;
  const change = receipt?.summary;
  const why =
    change?.outcome === "declined" ? "You declined it." : change?.why || result;
  const sent = receipt?.approved_input;
  const allowed = receipt?.allowed_at
    ? `You allowed it ${clock(receipt.allowed_at)}`
    : // Only a change that went out was allowed at all.
      change?.outcome === "made" || change?.outcome === "not_confirmed"
      ? "Allowed in connector settings"
      : undefined;
  return (
    <div id={id} className="chat-connector-step" data-step-detail="">
      {(why || limit?.retry_at || !sent) && (
        <div className="chat-connector-approval">
          <div className="chat-connector-input" data-exact="">
            <dl className="chat-connector-fields">
              <div>
                <dt>Why</dt>
                <dd>{why || "No reason was given."}</dd>
              </div>
              {limit?.retry_at && (
                <div>
                  <dt>Try again</dt>
                  <dd>{sentence(clock(limit.retry_at))}</dd>
                </div>
              )}
            </dl>
          </div>
        </div>
      )}
      {sent && (
        <ConnectorApprovalDetails
          approval={sent}
          action={connectorAction(call)}
          sent
          footer={
            allowed && (
              <div className="rich-card-footer chat-connector-step-footer">
                <span className="rich-card-footer-note">{allowed}</span>
                <OpenConnectorItem change={receipt.summary} />
              </div>
            )
          }
        />
      )}
    </div>
  );
}
