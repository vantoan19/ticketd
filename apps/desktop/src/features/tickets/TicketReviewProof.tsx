import { useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { CopyButton } from "@/components/ui/copy-button";
import { Separator } from "@/components/ui/separator";
import { StatusDot } from "@/components/ui/status-dot";
import {
  Popover,
  PopoverContent,
  PopoverTitle,
  PopoverTrigger,
} from "@/components/ui/popover";
import { ChevronDown, ChevronUp, File } from "lucide-react";
import type { Evidence } from "@/lib/api/client";
import { plural } from "@/lib/format";
import { evidenceIcons } from "./evidence-model";
import { useOpenTicket } from "./open-ticket";
import { SourceLink } from "./SourceLink";

const openCheckLimit = 2;

const previewKinds = ["pull_request", "verification", "commit"] as const;

export function TicketReviewProof({
  onEvidence,
  review,
  openChecks,
}: {
  onEvidence: () => void;
  review: boolean;
  openChecks: string[];
}) {
  const { value } = useOpenTicket("evidence");
  const [showAllChecks, setShowAllChecks] = useState(false);
  const openCheckListId = useId();
  if (review) {
    const uniqueOpenChecks = Array.from(new Set(openChecks));
    const hiddenCheckCount = Math.max(
      0,
      uniqueOpenChecks.length - openCheckLimit,
    );
    const shownChecks = showAllChecks
      ? uniqueOpenChecks
      : uniqueOpenChecks.slice(0, openCheckLimit);
    const evidence = value?.total ? value : null;
    if (!evidence && !uniqueOpenChecks.length) return null;
    const summary = evidence?.proof.find(
      (item) => item.kind === "verification",
    );
    return (
      <div className="ticket-decision-row ticket-report-proof" data-review="">
        {uniqueOpenChecks.length > 0 && (
          <div className="ticket-open-checks grid gap-1.5">
            <ul
              id={openCheckListId}
              className="grid min-w-0 gap-1.5"
              aria-label="Open checks"
            >
              {shownChecks.map((check) => (
                <li key={check}>
                  <StatusDot tone="attention" size={6} />
                  <span>{check}</span>
                </li>
              ))}
            </ul>
            {hiddenCheckCount > 0 && (
              <div className="ticket-open-checks-toggle">
                <Button
                  type="button"
                  variant="ghost"
                  size="quiet-disclosure"
                  aria-expanded={showAllChecks}
                  aria-controls={openCheckListId}
                  onClick={() => setShowAllChecks((was) => !was)}
                >
                  {showAllChecks ? (
                    <ChevronUp aria-hidden="true" />
                  ) : (
                    <ChevronDown aria-hidden="true" />
                  )}
                  {showAllChecks
                    ? "Show fewer checks"
                    : `+${plural(hiddenCheckCount, "more open check")}`}
                </Button>
              </div>
            )}
          </div>
        )}
        {evidence && (
          <ReviewEvidence evidence={evidence} onEvidence={onEvidence} />
        )}
        {summary && (
          <span className="ticket-evidence-summary">
            {[summary.name, shortValue(summary)].filter(Boolean).join(" · ")}
          </span>
        )}
      </div>
    );
  }
  if (!value?.total) return null;
  const hidden = value.total - value.proof.length;
  return (
    <div
      className="ticket-decision-row ticket-report-proof"
      role="group"
      aria-label="Update evidence"
    >
      {value.proof.map((item) => {
        const kind = item.kind;
        if (kind === "commit" || kind === "worktree") return null;
        const Icon = evidenceIcons[kind];
        const inlineValue = shortValue(item);
        const content = (
          <>
            {kind === "verification" ? (
              <DesktopIcon name="CheckCheck" size={14} />
            ) : (
              <Icon aria-hidden="true" size={14} />
            )}
            <span className="truncate">
              {item.name}
              {inlineValue && ` · ${inlineValue}`}
            </span>
          </>
        );
        return /^https:\/\/\S+$/.test(item.value) ? (
          <Button
            key={item.id}
            asChild
            variant="ghost"
            size="compact"
            className="min-w-0 max-w-full"
            data-proof={kind}
          >
            <SourceLink url={item.value} icon={false}>
              {content}
            </SourceLink>
          </Button>
        ) : (
          <Popover key={item.id}>
            <PopoverTrigger asChild>
              <Button
                variant="ghost"
                size="compact"
                className="min-w-0 max-w-full"
                aria-label={inlineValue ? item.name : undefined}
                aria-description={inlineValue}
                data-opens=""
                data-proof={kind}
              >
                {content}
              </Button>
            </PopoverTrigger>
            <PopoverContent align="start" aria-label={item.name}>
              <PopoverTitle>{item.name}</PopoverTitle>
              <p className="whitespace-pre-wrap break-words">{item.value}</p>
            </PopoverContent>
          </Popover>
        );
      })}
      {hidden > 0 && (
        <Button variant="ghost" size="compact" onClick={onEvidence}>
          +{hidden} evidence
        </Button>
      )}
    </div>
  );
}

/** A check's result, when it is short enough to sit beside its name. */
function shortValue(item: Evidence): string | undefined {
  const value = item.value.trim();
  return item.kind === "verification" &&
    value.length > 0 &&
    value.length <= 40 &&
    !/[\r\n\u2028\u2029]|\b(?:[a-z][\w+.-]*:\/\/|mailto:|www\.)/i.test(value)
    ? value
    : undefined;
}

function ReviewEvidence({
  evidence,
  onEvidence,
}: {
  evidence: { items: Evidence[]; proof: Evidence[]; total: number };
  onEvidence: () => void;
}) {
  const [open, setOpen] = useState(false);
  const title = useId();
  // The server includes ranked proof even if it is older than the first page.
  const available = [
    ...evidence.items,
    ...evidence.proof.filter(
      (proof) => !evidence.items.some((item) => item.id === proof.id),
    ),
  ];
  const preferred = previewKinds
    .map((kind) => available.find((item) => item.kind === kind))
    .filter((item) => item !== undefined);
  const items = [...new Set([...preferred, ...available])].slice(0, 3);

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button variant="ghost" size="compact">
          <File aria-hidden="true" data-icon="inline-start" />
          Evidence {evidence.total}
          <ChevronDown aria-hidden="true" data-icon="inline-end" />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" aria-labelledby={title}>
        <div className="grid gap-2">
          <PopoverTitle id={title}>Review evidence</PopoverTitle>
          <ul className="grid gap-1">
            {items.map((item, index) => {
              const Icon = evidenceIcons[item.kind];
              const url = /^https:\/\/\S+$/.test(item.value);
              return (
                <li key={item.id}>
                  {index > 0 && <Separator />}
                  <div className="flex items-start gap-2 py-1">
                    <Icon
                      aria-hidden="true"
                      size={14}
                      className="mt-0.5 shrink-0 text-muted-foreground"
                    />
                    <div className="min-w-0 grow wrap-anywhere">
                      {url ? (
                        <SourceLink url={item.value}>{item.name}</SourceLink>
                      ) : (
                        <>
                          <p>{item.name}</p>
                          <p className="ticket-decision-byline whitespace-pre-wrap">
                            {item.kind === "verification" ? (
                              item.value
                            ) : (
                              <code>{item.value}</code>
                            )}
                          </p>
                        </>
                      )}
                    </div>
                    {!url && item.kind !== "verification" && (
                      <CopyButton
                        label="Copy"
                        subject={item.name}
                        text={item.value}
                        size="icon-card"
                      />
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
          {evidence.total > items.length && (
            <Button
              variant="ghost"
              size="compact"
              className="justify-self-start"
              onClick={() => {
                setOpen(false);
                onEvidence();
              }}
            >
              All evidence
            </Button>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
