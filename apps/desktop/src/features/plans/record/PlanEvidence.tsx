import {
  Fragment,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  type RefObject,
} from "react";
import { Link2, MoreHorizontal, Pencil, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import { EvidenceEditor } from "@/features/tickets/EvidenceEditor";
import { useEvidenceDraft } from "@/features/tickets/use-evidence-draft";
import { ExternalLinkMenu } from "@/components/ui/record-link-menu";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Disclosure } from "@/components/ui/disclosure";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { SectionHeader } from "@/components/ui/section-header";
import { Time } from "@/components/ui/time";
import { Tooltip } from "@/components/ui/tooltip";
import { useStatusLine } from "@/components/ui/use-status-line";
import { RecordOriginLine } from "@/features/tickets/RecordOriginLine";
import { EvidenceValue } from "@/features/tickets/Evidence";
import {
  EvidenceVersionsTimeline,
  EvidenceVersionsTrigger,
  PullRequestEvidenceVersions,
} from "@/features/tickets/EvidenceHistory";
import { useEvidenceHistory } from "@/features/tickets/use-evidence-history";
import {
  evidenceIcons,
  saveFailure,
  typeNames,
} from "@/features/tickets/evidence-model";
import { evidenceOriginParts } from "@/features/tickets/record-origin";
import { useSources } from "@/features/settings/sources/use-sources";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  client,
  type Evidence as EvidenceRecord,
  type LinkedPullRequest,
} from "@/lib/api/client";
import type { PlanRecord } from "@/lib/api/plan-records";
import { plansClient } from "@/lib/api/plans";
import { workspaceClient } from "@/lib/api/workspace";
import { writeClipboard } from "@/lib/clipboard";
import { skip, useRead } from "@/lib/workspace-reads";
import { planEvidenceRestRead } from "../plan-reads";
import { useInRecordTab } from "@/features/tabs/record-tab-context";
import "@/features/tickets/evidence.css";

const shown = 4;

/**
 * The Plan's own Implementation evidence, never a member ticket's: pull
 * requests as rows, everything else as flat one-line records. The Add dialog is
 * also opened from the quiet add row, so it lives here even while the section
 * is folded away.
 */
export function PlanEvidence({
  planId,
  evidence,
  folded,
  addRequest,
  addTrigger,
  onChanged,
}: {
  planId: string;
  evidence: PlanRecord["evidence"];
  /** With no evidence the section is not drawn; the add row offers it. */
  folded: boolean;
  /** Bump to open Add evidence from outside the section. */
  addRequest: number;
  addTrigger?: RefObject<HTMLButtonElement | null>;
  onChanged: () => void;
}) {
  const { entries: sources } = useSources();
  const statusLine = useStatusLine();
  const inTab = useInRecordTab();
  const evidenceHistory = useEvidenceHistory();
  const [expanded, setExpanded] = useState(false);
  const [allLinks, setAllLinks] = useState(false);
  const editor = useEvidenceDraft();
  const { draft, editing, setDialogError, composing, setComposing } = editor;
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<FailureDescription | null>(null);
  const busy = useRef(false);
  const request = useRef<{ key: string; id: string } | null>(null);
  function requestId(key: string) {
    if (request.current?.key !== key)
      request.current = { key, id: crypto.randomUUID() };
    return request.current.id;
  }
  const seenRequest = useRef(addRequest);
  const trigger = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef<HTMLElement | null>(null);
  // The record carries one bounded page; expanding reads the rest and keeps prior rows if a refresh fails.
  const [keptRest, setKeptRest] = useState<{
    planId: string;
    items: PlanRecord["evidence"]["items"];
  } | null>(null);
  if (keptRest && keptRest.planId !== planId) setKeptRest(null);
  const totalCount = evidence.ordinary_total ?? evidence.items.length;
  const needsRest = expanded && evidence.items.length < totalCount;
  const restRead = useRead(
    planEvidenceRestRead,
    needsRest
      ? { planId, startOffset: evidence.items.length, total: totalCount }
      : skip,
    { active: needsRest },
  );
  if (
    needsRest &&
    restRead.current &&
    restRead.value !== undefined &&
    (keptRest?.planId !== planId || keptRest.items !== restRead.value)
  ) {
    setKeptRest({ planId, items: restRead.value });
  }
  const pageFailure = needsRest ? restRead.failure : null;
  const retainedRest =
    restRead.value ?? (keptRest?.planId === planId ? keptRest.items : []);
  const extraItems = needsRest
    ? retainedRest.filter(
        (entry) => !evidence.items.some((known) => known.id === entry.id),
      )
    : [];
  const items = [...evidence.items, ...extraItems];
  const links = evidence.pull_requests;
  // Three pull requests first; a single extra one is shown rather than folded.
  const foldedLinks = links.length > 4 ? links.length - 3 : 0;
  const total = evidence.total;

  function startAdding(opener: HTMLElement | null) {
    returnFocus.current = opener;
    editor.add();
  }
  const openFromQuietRow = useEffectEvent(() =>
    startAdding(addTrigger?.current ?? null),
  );
  useEffect(() => {
    if (seenRequest.current === addRequest) return;
    seenRequest.current = addRequest;
    openFromQuietRow();
  }, [addRequest]);
  function startEditing(item: EvidenceRecord, opener: HTMLElement | null) {
    returnFocus.current = opener;
    editor.edit(item);
  }
  async function save() {
    if (busy.current) return;
    busy.current = true;
    setPending(true);
    const id = requestId(JSON.stringify(["save", planId, editing?.id, draft]));
    try {
      if (editing)
        await plansClient.editEvidence(planId, editing.id, draft, id);
      else await plansClient.addEvidence(planId, draft, id);
      request.current = null;
      setComposing(false);
      editor.discard();
      onChanged();
    } catch (reason) {
      setDialogError(saveFailure(reason, Boolean(editing)));
    } finally {
      busy.current = false;
      setPending(false);
    }
  }
  async function remove(item: EvidenceRecord) {
    if (busy.current) return;
    busy.current = true;
    setPending(true);
    const id = requestId(JSON.stringify(["delete", planId, item.id]));
    try {
      await plansClient.deleteEvidence(planId, item.id, id);
      request.current = null;
      setError(null);
      statusLine.show({
        message: `Removed evidence ${item.name}`,
        undo: async () => {
          await client.undoEvidenceRemoval(id);
          onChanged();
        },
      });
      onChanged();
    } catch (reason) {
      setError(describeFailure(reason, "delete the evidence"));
    } finally {
      busy.current = false;
      setPending(false);
    }
  }
  function openFailed() {
    setError({
      code: "failed",
      title: "Couldn't open the link",
      sentence: "Copy it instead.",
      action: null,
      details: "",
    });
  }
  function copyLink(value: string) {
    void writeClipboard(value).then((failure) =>
      statusLine.show({
        message: failure
          ? `Couldn't copy the link: ${failure}.`
          : "Copied link",
      }),
    );
  }
  function pullRequestRow(link: LinkedPullRequest) {
    const [first] = link.evidence;
    if (!first) return null;
    const identity = `${link.key.repository} #${link.key.number}`;
    const url = first.value;
    return (
      <li
        key={`${link.key.repository}#${link.key.number}`}
        className="pull-request-row"
      >
        <div className="pull-request-heading">
          <span className="evidence-kind-icon text-muted-foreground">
            <DesktopIcon name="GitPullRequest" />
          </span>
          <ExternalLinkMenu
            href={url}
            onOpen={() => void workspaceClient.openLink(url).catch(openFailed)}
          >
            <span className="inline-flex min-w-0 max-w-full">
              <Tooltip content={first.name} overflowOnly>
                <Button
                  data-pull-request-title
                  type="button"
                  variant="ghost-foreground"
                  size="inline"
                  className="min-h-7 w-fit min-w-0 max-w-full justify-start"
                  aria-label={`Open ${first.name} on GitHub`}
                  onClick={() =>
                    void workspaceClient.openLink(url).catch(openFailed)
                  }
                >
                  <span className="truncate">{first.name}</span>
                  <DesktopIcon name="ArrowUpRight" data-icon="inline-end" />
                </Button>
              </Tooltip>
            </span>
          </ExternalLinkMenu>
          <Tooltip content={identity} overflowOnly>
            <span className="pull-request-identity font-mono text-xs text-muted-foreground">
              #{link.key.number}
            </span>
          </Tooltip>
          <span className="pull-request-actions evidence-reveal">
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <IconButton
                  label={`Evidence actions for ${identity}`}
                  type="button"
                  disabled={pending}
                  tooltipSide="top"
                >
                  <MoreHorizontal />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem onSelect={() => copyLink(url)}>
                  <Link2 aria-hidden="true" />
                  Copy link
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                {link.evidence.map((item) => (
                  <Fragment key={item.id}>
                    <DropdownMenuItem
                      onSelect={() => startEditing(item, trigger.current)}
                    >
                      <Pencil aria-hidden="true" />
                      Edit{link.evidence.length > 1 ? ` ${item.name}` : ""}
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      variant="destructive"
                      onSelect={() => void remove(item)}
                    >
                      <Trash2 aria-hidden="true" />
                      Delete{link.evidence.length > 1 ? ` ${item.name}` : ""}
                    </DropdownMenuItem>
                  </Fragment>
                ))}
              </DropdownMenuContent>
            </DropdownMenu>
          </span>
        </div>
        <div className="pull-request-meta text-xs text-muted-foreground">
          <span>Pull request</span>
          <span aria-hidden="true">·</span>
          <Time value={first.created_at} format="ago" />
          <RecordOriginLine parts={evidenceOriginParts(first)} />
        </div>
        <PullRequestEvidenceVersions
          items={link.evidence}
          history={evidenceHistory}
        />
      </li>
    );
  }
  function row(item: EvidenceRecord) {
    const Icon = evidenceIcons[item.kind];
    return (
      <li
        key={item.id}
        className="evidence-item"
        data-history-open={evidenceHistory.isOpen(item) || undefined}
      >
        <span
          className="evidence-kind-icon"
          role="img"
          aria-label={typeNames[item.kind]}
        >
          <Icon aria-hidden="true" />
        </span>
        <div className="evidence-item-name">
          <div className="evidence-item-title">
            <strong className="truncate">{item.name}</strong>
            <EvidenceVersionsTrigger item={item} history={evidenceHistory} />
          </div>
          <RecordOriginLine parts={evidenceOriginParts(item)} />
        </div>
        <EvidenceValue
          sources={sources}
          item={item}
          onOpenFailed={openFailed}
        />
        <span className="evidence-item-meta">
          {inTab ? (
            typeNames[item.kind]
          ) : (
            <Time
              value={item.versions?.length ? item.updated_at : item.created_at}
              format="ago"
            />
          )}
        </span>
        <span className="evidence-item-actions">
          <span className="evidence-reveal">
            <CopyButton
              label="Copy"
              subject={item.name}
              text={item.value}
              size="icon-row-action"
            />
          </span>
          <span className="evidence-reveal">
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <IconButton
                  tooltipSide="top"
                  type="button"
                  disabled={pending}
                  size="icon-row-action"
                  label={`Actions for ${item.name}`}
                >
                  <MoreHorizontal />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem
                  onSelect={() => startEditing(item, trigger.current)}
                >
                  <Pencil aria-hidden="true" />
                  Edit
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem
                  variant="destructive"
                  onSelect={() => void remove(item)}
                >
                  <Trash2 aria-hidden="true" />
                  Delete
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </span>
        </span>
        <EvidenceVersionsTimeline item={item} history={evidenceHistory} />
      </li>
    );
  }
  const hiddenCount = Math.max(
    0,
    (evidence.ordinary_total ?? items.length) - shown,
  );
  const hidden = items.slice(shown);
  return (
    <>
      {!folded && (
        <section
          aria-label="Evidence"
          className="plan-record-section evidence-section"
        >
          <SectionHeader
            title="Evidence"
            titleId={`plan-evidence-${planId}`}
            level={2}
            count={total || undefined}
            focusTarget
            actions={
              <Button
                ref={trigger}
                type="button"
                variant="ghost"
                size="quiet"
                onClick={(event) => startAdding(event.currentTarget)}
              >
                <DesktopIcon name="Plus" size={14} data-icon="inline-start" />
                Add
              </Button>
            }
          />
          {error && !composing && (
            <FailureAlert
              size="compact"
              failure={error}
              onRetry={() => {
                setError(null);
                onChanged();
              }}
            />
          )}
          {links.length > 0 && (
            <ul className="pull-request-list linked-pull-requests">
              {(allLinks || !foldedLinks ? links : links.slice(0, 3)).map(
                pullRequestRow,
              )}
            </ul>
          )}
          {foldedLinks > 0 && (
            <div className="plan-record-more">
              <Button
                type="button"
                variant="ghost"
                size="quiet"
                aria-expanded={allLinks}
                onClick={() => setAllLinks(!allLinks)}
              >
                {allLinks
                  ? "Show fewer"
                  : `Show ${foldedLinks.toLocaleString("en-US")} more`}
              </Button>
            </div>
          )}
          {items.length > 0 && (
            <ol className="evidence-list">{items.slice(0, shown).map(row)}</ol>
          )}
          {hiddenCount > 0 && hidden.length > 0 && (
            <Disclosure
              label={`${hiddenCount} more: ${hidden
                .slice(0, 2)
                .map((item) => item.name)
                .join(", ")}${hiddenCount > 2 ? ` +${hiddenCount - 2}` : ""}`}
              open={expanded}
              onOpenChange={setExpanded}
            >
              {expanded && (
                <ol className="evidence-list" start={shown + 1}>
                  {hidden.map(row)}
                </ol>
              )}
              {expanded && pageFailure && (
                <FailureAlert
                  size="compact"
                  failure={pageFailure}
                  onRetry={() => void restRead.retry()}
                />
              )}
            </Disclosure>
          )}
        </section>
      )}
      <EvidenceEditor
        editor={editor}
        owner="Plan"
        pending={pending}
        returnFocus={returnFocus}
        resolveReturnFocus={() => {
          if (returnFocus.current?.isConnected) return returnFocus.current;
          return folded ? (addTrigger?.current ?? null) : trigger.current;
        }}
        onSave={() => void save()}
      />
    </>
  );
}
