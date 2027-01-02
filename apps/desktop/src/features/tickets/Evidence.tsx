import { RecordOriginLine } from "./RecordOriginLine";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { evidenceOriginParts } from "./record-origin";
import { useSources } from "@/features/settings/sources/use-sources";
import type { SourceEntry } from "@/lib/api/sources";
import { useStatusLine } from "@/components/ui/use-status-line";
import { Pager } from "@/components/ui/pager";
import { Skeleton } from "@/components/ui/skeleton";
import { EmptyState } from "@/components/ui/empty-state";
import { Tooltip } from "@/components/ui/tooltip";
import { SectionHeader } from "@/components/ui/section-header";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { CopyButton } from "@/components/ui/copy-button";
import { Time } from "@/components/ui/time";
import { Alert, AlertDescription } from "@/components/ui/alert";
import {
  ChevronDown,
  ChevronUp,
  Copy,
  Link2,
  MoreHorizontal,
  Pencil,
  Trash2,
} from "@/lib/icons";
import { EvidenceEditor } from "./EvidenceEditor";
import { useEvidenceDraft } from "./use-evidence-draft";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useCopyText } from "@/components/ui/use-copy-text";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  classifyGithubPullRequest,
  githubPullRequestLink,
  type GithubPullRequestKey,
} from "@/lib/api/github-pull-requests";
import { workspaceClient } from "@/lib/api/workspace";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import "./evidence.css";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { revealInDetail } from "./detail-scroll";
import {
  client,
  type Evidence as EvidenceRecord,
  type LinkedPullRequest,
} from "@/lib/api/client";
import { useOpenTicket } from "@/features/tickets/open-ticket";
import { useOptionalMainObjectTabs } from "@/features/tabs/main-object-tabs-context";
import { LinkedPullRequests } from "./LinkedPullRequests";
import {
  EvidenceVersionsTimeline,
  EvidenceVersionsTrigger,
  PullRequestEvidenceVersions,
} from "./EvidenceHistory";
import { useEvidenceHistory } from "./use-evidence-history";
import { useLinkedPullRequests } from "./use-linked-pull-requests";
import {
  ARTIFACT_PREVIEW_CAP,
  artifactFoldLabel,
  evidenceIcons,
  isGithubLink,
  saveFailure,
  shortCommit,
  typeNames,
} from "./evidence-model";

const noItems: EvidenceRecord[] = [];
const noPullRequests: LinkedPullRequest[] = [];
/** A failure the page knows the words for, with nothing to put under Details. */
function plainFailure(title: string, text: string): FailureDescription {
  return { code: "failed", title, sentence: text, action: null, details: "" };
}

export function Evidence({
  trashed,
  folded = false,
  addRequest = 0,
  showRequest = 0,
  addTrigger,
  compact = false,
}: {
  /** Design v4 page: a quiet + (not "Add") and plain rows. */
  compact?: boolean;
  trashed: boolean;
  /**
   * With no evidence the section folds away; the context line offers Evidence….
   */
  folded?: boolean;
  /** Bump to open Add evidence from outside the section. */
  addRequest?: number;
  showRequest?: number;
  addTrigger?: HTMLElement | null;
}) {
  const { entries: sources } = useSources();
  const statusLine = useStatusLine();
  const copyText = useCopyText();
  const evidenceHistory = useEvidenceHistory();
  const { record, changed: ticketChanged } = useOpenTicket();
  const tabs = useOptionalMainObjectTabs();
  const reference = record.reference;
  // The Open Ticket serves the records, a page at a time, and re-reads every
  // page it has loaded whenever the workspace changes.
  const read = useOpenTicket("evidence");
  const loaded = read.value !== undefined;
  const items = read.value?.items ?? noItems;
  const total = read.value?.total ?? 0;
  const pullRequests = read.value?.pullRequests ?? noPullRequests;
  const pullRequestState = useLinkedPullRequests(
    reference,
    record.project_id,
    pullRequests,
  );
  const allLoaded = [
    ...items,
    ...pullRequests.flatMap((link) => link.evidence),
  ];
  const [expanded, setExpanded] = useState(false);
  const artifactsId = useId();
  const section = useRef<HTMLElement>(null);
  const show = useRef(showRequest);
  useLayoutEffect(() => {
    if (show.current === showRequest) return;
    show.current = showRequest;
    setExpanded(true);
    const heading = section.current?.querySelector<HTMLElement>(
      "[data-focus-target]",
    );
    if (heading) {
      heading.focus({ preventScroll: true });
      revealInDetail(heading);
    }
  }, [showRequest]);
  const editor = useEvidenceDraft();
  const { draft, setDraft, editing, composing, setDialogError, setComposing } =
    editor;
  const [githubDraft, setGithubDraft] = useState<{
    value: string;
    pullRequest: GithubPullRequestKey | null;
  } | null>(null);
  const suggestForValue = useRef<string | null>(null);
  const draftValue = draft.value;
  const githubCandidate = composing && isGithubLink(draftValue);
  useEffect(() => {
    if (trashed || !githubCandidate) return;
    let current = true;
    void classifyGithubPullRequest(draftValue.trim())
      .catch(() => null)
      .then((pullRequest) => {
        if (!current) return;
        setGithubDraft({ value: draftValue, pullRequest });
        if (suggestForValue.current !== draftValue) return;
        suggestForValue.current = null;
        if (pullRequest) {
          setDraft((draft) =>
            draft.value === draftValue
              ? {
                  ...draft,
                  kind: "pull_request",
                  name: draft.name || `PR #${pullRequest.number}`,
                }
              : draft,
          );
        }
      });
    return () => {
      current = false;
    };
  }, [draftValue, githubCandidate, setDraft, trashed]);
  // The section's own failures (delete, open) and the dialog's own save
  // failure are kept apart, so neither shows up in the other's place. A
  // failure to read comes from the read and stays until a read succeeds.
  const [ownError, setError] = useState<FailureDescription | null>(null);
  const error = ownError ?? read.failure;
  const [deleteRetry, setDeleteRetry] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const request = useRef<{ key: string; id: string } | null>(null);
  const pendingRef = useRef(false);
  function requestId(key: string) {
    if (request.current?.key !== key)
      request.current = { key, id: crypto.randomUUID() };
    return request.current.id;
  }
  const menuTriggers = useRef(new Map<string, HTMLElement>());
  const returnFocus = useRef<HTMLElement | null>(null);
  async function save() {
    if (pendingRef.current) return;
    pendingRef.current = true;
    setPending(true);
    const id = requestId(
      JSON.stringify(["save", reference, editing?.id, draft]),
    );
    try {
      if (editing) await client.editEvidence(reference, editing.id, draft, id);
      else await client.addEvidence(reference, draft, id);
      request.current = null;
      editor.discard();
      setComposing(false);
      await ticketChanged();
    } catch (reason) {
      setDialogError(saveFailure(reason, Boolean(editing)));
    } finally {
      pendingRef.current = false;
      setPending(false);
    }
  }
  async function remove(id: string) {
    if (pendingRef.current) return;
    pendingRef.current = true;
    setPending(true);
    const writeId = requestId(JSON.stringify(["delete", reference, id]));
    try {
      const removed = allLoaded.find((item) => item.id === id);
      await client.deleteEvidence(reference, id, writeId);
      request.current = null;
      setDeleteRetry(null);
      setError(null);
      if (removed)
        statusLine.show({
          message: `Removed evidence ${removed.name}`,
          undo: async () => {
            await client.undoEvidenceRemoval(writeId);
            setError(null);
            await ticketChanged();
          },
        });
      await ticketChanged();
    } catch (reason) {
      setDeleteRetry(id);
      setError(describeFailure(reason, "delete the evidence"));
    } finally {
      pendingRef.current = false;
      setPending(false);
    }
  }
  const current = editing && allLoaded.find((item) => item.id === editing.id);
  const changed =
    editing &&
    (!current ||
      current.updated_at !== editing.updated_at ||
      current.value !== editing.value ||
      current.name !== editing.name ||
      current.kind !== editing.kind);
  function startAdding(trigger = addTrigger) {
    returnFocus.current = trigger ?? null;
    if (editing) suggestForValue.current = null;
    editor.add();
  }
  // The calm empty ticket's "+ Evidence" asks for the dialog from outside.
  const seenAddRequest = useRef(addRequest);
  useEffect(() => {
    if (addRequest === seenAddRequest.current) return;
    seenAddRequest.current = addRequest;
    startAdding();
  });
  const empty = loaded && total === 0;
  function changeValue(value: string) {
    // A pasted pull request link fills the type and a name (S11).
    const onGithub = isGithubLink(value);
    suggestForValue.current = !editing && onGithub ? value : null;
    const source =
      !editing && !onGithub ? presentPullRequest(value.trim(), sources) : null;
    setDraft((draft) =>
      source
        ? {
            ...draft,
            value,
            kind: "pull_request",
            name: draft.name || `PR #${source.number}`,
          }
        : { ...draft, value },
    );
  }
  const draftGithubPullRequest =
    draft.kind === "pull_request" && githubDraft?.value === draftValue
      ? githubDraft.pullRequest
      : null;
  const draftConnectorPullRequest =
    draft.kind === "pull_request" && !githubCandidate
      ? presentPullRequest(draftValue.trim(), sources)
      : null;
  const ordinaryTotal = read.value?.ordinaryTotal ?? items.length;
  const visibleItems = expanded ? items : items.slice(0, ARTIFACT_PREVIEW_CAP);
  const hiddenCount = Math.max(0, ordinaryTotal - ARTIFACT_PREVIEW_CAP);
  let latestCheckedAt: string | null = null;
  for (const watch of pullRequestState.watches.values()) {
    const checkedAt = watch.observation?.last_checked_at;
    if (!checkedAt) continue;
    if (
      !latestCheckedAt ||
      Date.parse(checkedAt) > Date.parse(latestCheckedAt)
    ) {
      latestCheckedAt = checkedAt;
    }
  }
  function startEditing(item: EvidenceRecord, trigger: string) {
    // The menu closes as the dialog opens, so name the control focus returns to.
    returnFocus.current = menuTriggers.current.get(trigger) ?? null;
    suggestForValue.current = null;
    editor.edit(item);
  }
  function evidenceMenuItems(
    item: EvidenceRecord,
    trigger: string,
    copy = false,
  ) {
    return (
      <EvidenceRows
        item={item}
        copy={copy}
        onEdit={() => startEditing(item, trigger)}
        onDelete={() => void remove(item.id)}
      />
    );
  }
  function openFailed() {
    setDeleteRetry(null);
    setError(plainFailure("Couldn't open the link", "Copy it instead."));
  }
  function pullRequestMenuRows(link: LinkedPullRequest, identity: string) {
    return (
      <PullRequestEvidenceMenuRows
        link={link}
        trashed={trashed}
        onCopyLink={(value) => copyText("link", value)}
        onOpenGithub={
          tabs
            ? () => {
                const url = githubPullRequestLink(link.key);
                if (url) void workspaceClient.openLink(url).catch(openFailed);
              }
            : undefined
        }
        onEdit={(item) => startEditing(item, identity)}
        onDelete={(item) => void remove(item.id)}
      />
    );
  }
  function pullRequestActions(link: LinkedPullRequest, identity: string) {
    const [first] = link.evidence;
    const multiple = link.evidence.length > 1;
    if (!first) return null;
    if (trashed && !multiple) {
      return (
        <IconButton
          label={`Copy link for ${identity}`}
          disabled={pending}
          tooltipSide="top"
          onClick={() => copyText("link", first.value)}
        >
          <Link2 aria-hidden="true" />
        </IconButton>
      );
    }
    return (
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <IconButton
            ref={(element) => {
              if (element) menuTriggers.current.set(identity, element);
              else menuTriggers.current.delete(identity);
            }}
            label={`Evidence actions for ${identity}`}
            type="button"
            disabled={pending}
            tooltipSide="top"
          >
            <MoreHorizontal />
          </IconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" indicators={!trashed && multiple}>
          {pullRequestMenuRows(link, identity)}
        </DropdownMenuContent>
      </DropdownMenu>
    );
  }
  function evidenceRow(item: EvidenceRecord) {
    const Icon = evidenceIcons[item.kind];
    return (
      <ContextMenuTarget
        key={item.id}
        label={`${item.name} actions`}
        disabled={trashed || pending}
        menu={() => evidenceMenuItems(item, item.id, true)}
      >
        <li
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
            onOpenCommit={
              tabs
                ? () => {
                    tabs.registry
                      .forOwner({ kind: "ticket", id: reference })
                      .open({
                        kind: "turn-changes",
                        title: `Commit ${shortCommit(item.value)}`,
                        scope: `commit:${item.id}`,
                        evidenceId: item.id,
                      });
                  }
                : undefined
            }
          />
          <span className="evidence-item-meta evidence-hide-on-hover">
            <Time
              value={item.versions?.length ? item.updated_at : item.created_at}
            />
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
            {!trashed && (
              <span className="evidence-reveal">
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <IconButton
                      ref={(element) => {
                        if (element) menuTriggers.current.set(item.id, element);
                        else menuTriggers.current.delete(item.id);
                      }}
                      tooltipSide="top"
                      type="button"
                      size="icon-row-action"
                      disabled={pending}
                      label={`Actions for ${item.name}`}
                    >
                      <MoreHorizontal />
                    </IconButton>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end">
                    {evidenceMenuItems(item, item.id)}
                  </DropdownMenuContent>
                </DropdownMenu>
              </span>
            )}
          </span>
          <EvidenceVersionsTimeline item={item} history={evidenceHistory} />
        </li>
      </ContextMenuTarget>
    );
  }
  return (
    <section
      ref={section}
      aria-label="Evidence"
      className="evidence-section"
      hidden={empty && folded && !error}
    >
      <SectionHeader
        title="Evidence"
        titleId="ticket-evidence-heading"
        level={2}
        count={total || undefined}
        variant="compact"
        focusTarget
        actions={
          pullRequests.length > 0 || (!trashed && total > 0) ? (
            <>
              {pullRequests.length > 0 && (
                <>
                  {(pullRequestState.checking || latestCheckedAt) && (
                    <span className="evidence-freshness">
                      {pullRequestState.checking ? (
                        "Checking…"
                      ) : (
                        <>
                          Checked <Time value={latestCheckedAt!} />
                        </>
                      )}
                    </span>
                  )}
                  <IconButton
                    label="Refresh pull requests"
                    size="icon-quiet"
                    busy={pullRequestState.checking}
                    onClick={pullRequestState.refresh}
                    tooltipSide="top"
                  >
                    <span
                      className={
                        pullRequestState.checking
                          ? "evidence-refresh-spinning"
                          : "evidence-refresh"
                      }
                    >
                      <DesktopIcon name="RefreshCw" size={14} />
                    </span>
                  </IconButton>
                </>
              )}
              {!trashed && total > 0 && (
                <Button
                  type="button"
                  variant="ghost"
                  size={compact ? "icon-compact" : "quiet"}
                  aria-label="Add evidence"
                  onClick={(event) => startAdding(event.currentTarget)}
                >
                  <DesktopIcon name="Plus" size={14} data-icon="inline-start" />
                  {!compact && "Add"}
                </Button>
              )}
            </>
          ) : undefined
        }
      />
      {!loaded && !error && (
        <div role="status" aria-label="Loading evidence">
          <ol className="evidence-list" aria-hidden="true">
            {[0, 1, 2].map((row) => (
              <li key={row} className="evidence-item">
                <span className="evidence-kind-icon">
                  <Skeleton className="h-4 w-4" />
                </span>
                <span className="evidence-item-name">
                  <Skeleton className="h-4 w-28 max-w-full" />
                </span>
                <span className="evidence-item-value">
                  <Skeleton className="h-4 w-24 max-w-full" />
                </span>
                <span className="evidence-item-meta">
                  <Skeleton className="h-4 w-12" />
                </span>
              </li>
            ))}
          </ol>
        </div>
      )}
      {empty && !folded && (
        <EmptyState size="inline" plain description="No evidence yet." />
      )}
      {error && !composing && (
        <FailureAlert
          size="compact"
          failure={error}
          onRetry={() => {
            if (deleteRetry) {
              void remove(deleteRetry);
              return;
            }
            setError(null);
            read.retry();
          }}
        />
      )}
      {(pullRequests.length > 0 || items.length > 0) && (
        <div className="evidence-proof-tray">
          <LinkedPullRequests
            projectId={record.project_id}
            links={pullRequests}
            state={pullRequestState}
            versions={(link) => (
              <PullRequestEvidenceVersions
                items={link.evidence}
                history={evidenceHistory}
              />
            )}
            openLink={(url) =>
              void workspaceClient.openLink(url).catch(openFailed)
            }
            openChanges={
              tabs
                ? (link, title) => {
                    const evidenceId = link.evidence[0]?.id;
                    if (evidenceId)
                      tabs.registry
                        .forOwner({ kind: "ticket", id: reference })
                        .open({
                          kind: "pull-request",
                          title,
                          request: link.key,
                          evidenceId,
                        });
                  }
                : undefined
            }
            actions={pullRequestActions}
            rowMenu={pullRequestMenuRows}
            rowIndicators={(link) => !trashed && link.evidence.length > 1}
            rowMenuDisabled={pending}
          />
          {items.length > 0 && (
            <>
              {ordinaryTotal > 1 && (
                <div className="evidence-tray-subheading" aria-hidden="true">
                  Verifications &amp; Git artifacts ({ordinaryTotal})
                </div>
              )}
              {/* WebKit can drop list semantics when the CSS hides the markers. */}
              <ol
                id={artifactsId}
                className="evidence-list"
                role="list"
                aria-label={`Verifications & Git artifacts (${ordinaryTotal})`}
              >
                {visibleItems.map(evidenceRow)}
              </ol>
              {expanded && read.more && (
                <Pager noun="evidence" onMore={read.showMore} />
              )}
              {hiddenCount > 0 && items.length > ARTIFACT_PREVIEW_CAP && (
                <button
                  type="button"
                  className="evidence-tray-fold"
                  aria-expanded={expanded}
                  aria-controls={artifactsId}
                  onClick={() => setExpanded((open) => !open)}
                >
                  <span className="evidence-tray-fold-label">
                    {expanded ? (
                      <ChevronUp aria-hidden="true" />
                    ) : (
                      <ChevronDown aria-hidden="true" />
                    )}
                    <span>{artifactFoldLabel(hiddenCount, expanded)}</span>
                  </span>
                </button>
              )}
            </>
          )}
        </div>
      )}
      <EvidenceEditor
        editor={editor}
        owner="ticket"
        pending={pending}
        readOnly={trashed}
        returnFocus={returnFocus}
        onDiscard={() => {
          suggestForValue.current = null;
        }}
        onChangeKind={() => {
          suggestForValue.current = null;
        }}
        onChangeValue={changeValue}
        blockedReason={
          githubCandidate && githubDraft?.value !== draftValue
            ? "Checking the GitHub link…"
            : null
        }
        footerNote={
          draftGithubPullRequest
            ? "After saving, Ticketd checks this pull request with your GitHub CLI login."
            : draftConnectorPullRequest &&
              "Live status is available for github.com pull requests."
        }
        onSave={() => void save()}
      >
        {changed && (
          <Alert tone="attention" size="compact" role="status">
            <AlertDescription>
              This evidence changed while you were editing. Saving replaces it
              with your draft.
            </AlertDescription>
          </Alert>
        )}
      </EvidenceEditor>
    </section>
  );
}

function PullRequestEvidenceMenuRows({
  link,
  trashed,
  onCopyLink,
  onOpenGithub,
  onEdit,
  onDelete,
}: {
  link: LinkedPullRequest;
  trashed: boolean;
  onCopyLink: (value: string) => void;
  onOpenGithub?: (() => void) | undefined;
  onEdit: (item: EvidenceRecord) => void;
  onDelete: (item: EvidenceRecord) => void;
}) {
  const { Item, Separator, Sub, SubTrigger, SubContent, Label } =
    useMenuParts();
  const [first] = link.evidence;
  const multiple = link.evidence.length > 1;
  if (!first) return null;
  if (trashed && !multiple) {
    return (
      <Item onSelect={() => onCopyLink(first.value)}>
        <Link2 aria-hidden="true" />
        Copy link
      </Item>
    );
  }
  const open = onOpenGithub && (
    <Item onSelect={onOpenGithub}>
      <DesktopIcon name="ArrowUpRight" size="inherit" />
      Open on GitHub
    </Item>
  );
  const itemActions = (item: EvidenceRecord) => (
    <>
      <Item onSelect={() => onEdit(item)}>
        <Pencil aria-hidden="true" />
        Edit…
      </Item>
      <Item onSelect={() => onCopyLink(item.value)}>
        <Link2 aria-hidden="true" />
        Copy link
      </Item>
      <Separator />
      <Item variant="destructive" onSelect={() => onDelete(item)}>
        <Trash2 aria-hidden="true" />
        Delete
      </Item>
    </>
  );
  if (!multiple)
    return (
      <>
        {open}
        {itemActions(first)}
      </>
    );
  return (
    <>
      {open}
      {link.evidence.map((item) => {
        const origin = evidenceOriginParts(item);
        const originText = origin.filter(Boolean).join(" · ");
        if (trashed) {
          return (
            <Item
              key={item.id}
              className="items-start"
              aria-label={`Copy link for ${item.name}`}
              {...(originText && { "aria-description": originText })}
              onSelect={() => onCopyLink(item.value)}
            >
              <Link2 aria-hidden="true" />
              <div>
                Copy link for {item.name}
                <RecordOriginLine parts={origin} />
              </div>
            </Item>
          );
        }
        const ItemIcon = evidenceIcons[item.kind];
        return (
          <Sub key={item.id}>
            <SubTrigger>
              <ItemIcon aria-hidden="true" />
              {item.name}
            </SubTrigger>
            <SubContent>
              {origin.some(Boolean) && (
                <Label>
                  <RecordOriginLine parts={origin} />
                </Label>
              )}
              {itemActions(item)}
            </SubContent>
          </Sub>
        );
      })}
    </>
  );
}

/**
 * A record's rows, written once for its "…" menu and its right-click menu:
 * Edit…, Copy (the evidence itself, right-click only: the row has a Copy
 * button), then Delete, which stays undoable from the status line.
 */
function EvidenceRows({
  item,
  copy,
  onEdit,
  onDelete,
}: {
  item: EvidenceRecord;
  copy: boolean;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const { Item, Separator } = useMenuParts();
  const copied = useCopyText();
  return (
    <>
      <Item onSelect={onEdit}>
        <Pencil aria-hidden="true" />
        Edit…
      </Item>
      {copy && (
        <Item onSelect={() => copied(item.name, item.value)}>
          <Copy aria-hidden="true" />
          Copy
        </Item>
      )}
      <Separator />
      <Item variant="destructive" onSelect={onDelete}>
        <Trash2 aria-hidden="true" />
        Delete
      </Item>
    </>
  );
}

function presentPullRequest(value: string, sources: readonly SourceEntry[]) {
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return null;
  }
  if (
    url.protocol !== "https:" ||
    url.username ||
    url.password ||
    url.search ||
    url.hash
  )
    return null;
  const [owner, project, segment, number, ...rest] = url.pathname
    .replace(/^\/|\/$/g, "")
    .split("/");
  if (
    !owner ||
    !project ||
    !number ||
    !/^[0-9]+$/.test(number) ||
    rest.length > 0
  )
    return null;
  const recognized =
    (url.host === "github.com" && segment === "pull") ||
    sources.some(({ source }) => {
      const link = source.presentation?.pull_request_link;
      return (
        link &&
        link.host === url.host &&
        link.segment === segment?.toLowerCase()
      );
    });
  return recognized
    ? { repository: `${owner}/${project}`, number, host: url.host }
    : null;
}

/**
 * The record's value: a link that opens when it is an
 * address (a pull request reads "owner/repo #57"), a short commit with the
 * full hash in a tooltip, or the text itself.
 */
export function EvidenceValue({
  item,
  sources,
  onOpenFailed,
  onOpenCommit,
}: {
  item: EvidenceRecord;
  sources: readonly SourceEntry[];
  onOpenFailed: () => void;
  onOpenCommit?: (() => void) | undefined;
}) {
  if (
    item.kind === "commit" &&
    onOpenCommit &&
    /^[a-f\d]{7,64}$/i.test(item.value.trim())
  ) {
    return (
      <span className="evidence-item-value">
        <Tooltip content={item.value}>
          <Button
            type="button"
            variant="link"
            size="inline"
            aria-label={`Open commit ${shortCommit(item.value)}`}
            onClick={onOpenCommit}
          >
            {shortCommit(item.value)}
          </Button>
        </Tooltip>
      </span>
    );
  }
  if (/^https:\/\/\S+$/.test(item.value)) {
    const pr = presentPullRequest(item.value, sources);
    return (
      <span className="evidence-item-value">
        <Tooltip content={item.value}>
          <Button
            type="button"
            variant="link"
            size="inline"
            aria-label={`Open ${item.name}`}
            onClick={() =>
              void workspaceClient.openLink(item.value).catch(onOpenFailed)
            }
          >
            <span className="truncate">
              {pr ? `${pr.repository} #${pr.number}` : readableUrl(item.value)}
            </span>
          </Button>
        </Tooltip>
      </span>
    );
  }
  return (
    <Tooltip content={item.value}>
      <p
        className="evidence-item-value"
        data-kind={item.kind === "verification" ? "text" : "code"}
        tabIndex={0}
      >
        {item.kind === "commit" ? shortCommit(item.value) : item.value}
      </p>
    </Tooltip>
  );
}

/** An address without its scheme or a trailing slash: "example.com/runs/42". */
function readableUrl(value: string) {
  return value.replace(/^https:\/\//, "").replace(/\/$/, "");
}
