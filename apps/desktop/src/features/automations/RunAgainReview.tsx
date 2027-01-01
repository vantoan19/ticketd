import { useId, useState, type RefObject } from "react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { connectorToolName } from "@/features/settings/plugins/connector-tools";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";
import {
  ConnectorLogosContext,
  useInstalledConnectorLogos,
} from "@/features/settings/plugins/connector-logos";
import { connectorName } from "@/lib/api/connector-call";
import { workspaceClient } from "@/lib/api/workspace";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plural } from "@/lib/format";
import "./automations.css";
import type { AutomationConnectorEffect } from "./client";

/** What a built-in tool did, said before its target: "Comment on MOR-119". */
const CHANGES: Record<string, string> = {
  "linear/create_issue": "New issue",
  "linear/update_issue": "Change to",
  "linear/create_comment": "Comment on",
  "linear/CreateIssue": "New issue",
  "linear/UpdateIssue": "Change to",
  "linear/PostComment": "Comment on",
  "notion/notion-create-pages": "New page",
  "notion/notion-update-page": "Change to",
  "notion/notion-create-comment": "Comment on",
  "atlassian/createJiraIssue": "New issue",
  "atlassian/editJiraIssue": "Change to",
  "atlassian/transitionJiraIssue": "New status for",
  "atlassian/addOrEditJiraIssueComment": "Comment on",
  "atlassian/createConfluenceContent": "New page",
  "atlassian/updateConfluenceContent": "Change to",
  "atlassian/createConfluenceComment": "Comment on",
};

function said({ connector, tool, target }: AutomationConnectorEffect) {
  const known = CHANGES[`${connector}/${tool}`];
  // The target of a plugin’s own tool is the service it called.
  return known
    ? { change: `${known} ${target}`, service: connectorName(connector) }
    : { change: connectorToolName(tool), service: target };
}

export function RunAgainReview({
  effects,
  automationName,
  busy,
  onClose,
  onRunAgain,
  returnFocus,
  failure,
}: {
  effects: AutomationConnectorEffect[] | null;
  automationName: string | undefined;
  busy: boolean;
  onClose: () => void;
  onRunAgain: () => void;
  returnFocus: RefObject<HTMLButtonElement | null>;
  failure: FailureDescription | null;
}) {
  const [linkFailure, setLinkFailure] = useState<FailureDescription | null>(
    null,
  );
  const headingId = useId();
  const made = effects?.filter((effect) => effect.confirmed).length ?? 0;
  const unconfirmed = (effects?.length ?? 0) - made;
  const summary = [
    made > 0 && `${plural(made, "change")} made`,
    unconfirmed > 0 && `${unconfirmed.toLocaleString("en-US")} not confirmed`,
  ]
    .filter(Boolean)
    .join(" · ");

  const logos = useInstalledConnectorLogos(
    !!effects?.some(({ connector }) => connector.startsWith("plugin:")),
  );

  return (
    <ConnectorLogosContext value={logos}>
      <DialogShell
        open={effects !== null}
        onOpenChange={(open) => {
          if (!open) {
            onClose();
            setLinkFailure(null);
          }
        }}
        returnFocus={returnFocus}
        size="sm"
        title={automationName ? `Run “${automationName}” again?` : "Run again?"}
        description="The new run may do these a second time. Check what isn’t confirmed first."
        primaryLabel="Run again"
        blockedReason={null}
        primaryIcon={<DesktopIcon name="RotateCcw" />}
        onSubmit={onRunAgain}
        busy={busy}
        preventDismiss={busy}
      >
        {failure && <FailureAlert failure={failure} size="compact" />}
        {linkFailure && <FailureAlert failure={linkFailure} size="compact" />}
        <Card asChild>
          <section className="run-again-receipt" aria-labelledby={headingId}>
            <header className="run-again-receipt-head">
              <DesktopIcon name="ArrowUpRight" />
              <h3 id={headingId} className="flex-1 font-medium">
                The earlier run
              </h3>
              <span className="text-muted-foreground">{summary}</span>
            </header>
            <ul role="list">
              {effects?.map((effect) => {
                const { id, connector, link, confirmed } = effect;
                const { change, service } = said(effect);
                return (
                  <li
                    key={id}
                    className="run-again-receipt-row"
                    data-unconfirmed={confirmed ? undefined : ""}
                  >
                    <ConnectorMark id={connector} />
                    <span className="min-w-0 flex-1 wrap-anywhere">
                      <span className="me-2">{change}</span>
                      <span className="inline-block text-muted-foreground">
                        {service}
                      </span>
                    </span>
                    <span className={confirmed ? "sr-only" : "shrink-0"}>
                      {confirmed ? "Made" : "Not confirmed"}
                    </span>
                    {link?.startsWith("https://") && (
                      <Button
                        type="button"
                        size="inline"
                        variant="link"
                        aria-label={`Open ${change}`}
                        onClick={() => {
                          setLinkFailure(null);
                          void workspaceClient
                            .openLink(link)
                            .catch((reason: unknown) => {
                              setLinkFailure(
                                describeFailure(reason, "open the item"),
                              );
                            });
                        }}
                      >
                        Open
                        <DesktopIcon
                          name="ExternalLink"
                          size={14}
                          data-icon="inline-end"
                        />
                      </Button>
                    )}
                  </li>
                );
              })}
            </ul>
          </section>
        </Card>
      </DialogShell>
    </ConnectorLogosContext>
  );
}
