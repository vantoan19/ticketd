import { Fragment, useEffect, useId, useRef, useState } from "react";
import {
  ArrowUpRight,
  GitPullRequest,
  Link2,
  MoreHorizontal,
  Pencil,
  Plus,
  Trash2,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { ExternalLinkMenu } from "@/components/ui/record-link-menu";
import { Disclosure } from "@/components/ui/disclosure";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { SectionHeader } from "@/components/ui/section-header";
import { Textarea } from "@/components/ui/textarea";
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
  valueLabels,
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
  type EvidenceInput,
  type LinkedPullRequest,
} from "@/lib/api/client";
import type { PlanRecord } from "@/lib/api/plan-records";
import { plansClient } from "@/lib/api/plans";
import { workspaceClient } from "@/lib/api/workspace";
import { writeClipboard } from "@/lib/clipboard";
import "@/features/tickets/evidence.css";

const blank: EvidenceInput = {
  kind: "pull_request",
  name: "",
  value: "",
  editing_agent: null,
};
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
  onChanged,
}: {
  planId: string;
  evidence: PlanRecord["evidence"];
  /** With no evidence the section is not drawn; the add row offers it. */
  folded: boolean;
  /** Bump to open Add evidence from outside the section. */
  addRequest: number;
  onChanged: () => void;
}) {
  const { entries: sources } = useSources();
  const statusLine = useStatusLine();
  const evidenceHistory = useEvidenceHistory();
  const formId = useId();
  const [expanded, setExpanded] = useState(false);
  const [composing, setComposing] = useState(false);
  const [editing, setEditing] = useState<EvidenceRecord | null>(null);
  const [draft, setDraft] = useState<EvidenceInput>(blank);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<FailureDescription | null>(null);
  const [dialogError, setDialogError] = useState<FailureDescription | null>(
    null,
  );
  const busy = useRef(false);
  const request = useRef<{ key: string; id: string } | null>(null);
  function requestId(key: string) {
    if (request.current?.key !== key)
      request.current = { key, id: crypto.randomUUID() };
    return request.current.id;
  }
  const [seenRequest, setSeenRequest] = useState(addRequest);
  const trigger = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef<HTMLElement | null>(null);
  // The record carries one bounded page; expanding reads the rest.
  const [rest, setRest] = useState<{
    source: PlanRecord["evidence"];
    items: PlanRecord["evidence"]["items"];
  } | null>(null);
  // A failed page belongs to the evidence it was read for; fresh evidence drops it.
  const [failedPage, setFailedPage] = useState<{
    source: PlanRecord["evidence"];
    failure: FailureDescription;
  } | null>(null);
  const pageFailure =
    failedPage?.source === evidence ? failedPage.failure : null;
  const [pageAttempt, setPageAttempt] = useState(0);
  useEffect(() => {
    const total = evidence.ordinary_total ?? evidence.items.length;
    if (!expanded || evidence.items.length >= total) return;
    let current = true;
    void (async () => {
      const more: PlanRecord["evidence"]["items"] = [];
      while (evidence.items.length + more.length < total) {
        const page = await plansClient.evidencePage(
          planId,
          evidence.items.length + more.length,
        );
        if (page.items.length === 0) break;
        more.push(...page.items);
      }
      if (!current) return;
      setRest({ source: evidence, items: more });
      setFailedPage(null);
    })().catch((reason: unknown) => {
      if (current)
        setFailedPage({
          source: evidence,
          failure: describeFailure(reason, "load the rest of the evidence"),
        });
    });
    return () => {
      current = false;
    };
  }, [expanded, evidence, planId, pageAttempt]);
  const items =
    rest?.source === evidence
      ? [...evidence.items, ...rest.items]
      : evidence.items;
  const links = evidence.pull_requests;
  const total = evidence.total;

  function startAdding() {
    returnFocus.current = trigger.current;
    setEditing(null);
    setDraft(blank);
    setDialogError(null);
    setComposing(true);
  }
  if (seenRequest !== addRequest) {
    setSeenRequest(addRequest);
    setEditing(null);
    setDraft(blank);
    setDialogError(null);
    setComposing(true);
  }
  function startEditing(item: EvidenceRecord, opener: HTMLElement | null) {
    returnFocus.current = opener;
    setEditing(item);
    setDraft({
      kind: item.kind,
      name: item.name,
      value: item.value,
      editing_agent: item.editing_agent,
    });
    setDialogError(null);
    setComposing(true);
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
      setEditing(null);
      setDraft(blank);
      setDialogError(null);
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
            <GitPullRequest aria-hidden="true" />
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
                  <ArrowUpRight data-icon="inline-end" />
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
          <Time
            value={item.versions?.length ? item.updated_at : item.created_at}
            format="ago"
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
                onClick={startAdding}
              >
                <Plus data-icon="inline-start" aria-hidden="true" />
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
              {links.map(pullRequestRow)}
            </ul>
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
                  onRetry={() => {
                    setFailedPage(null);
                    setPageAttempt((count) => count + 1);
                  }}
                />
              )}
            </Disclosure>
          )}
        </section>
      )}
      <DialogShell
        open={composing}
        onOpenChange={setComposing}
        onCancel={() => {
          setDraft(blank);
          setEditing(null);
          setDialogError(null);
        }}
        title={editing ? "Edit evidence" : "Add evidence"}
        description={
          editing
            ? "Change this record."
            : "Record a pull request, commit, branch, worktree, or verification for this Plan."
        }
        primaryLabel={editing ? "Save evidence" : "Add evidence"}
        submitShortcut
        blockedReason={
          !draft.name.trim()
            ? "Add a name to continue."
            : !draft.value.trim()
              ? "Add the evidence to continue."
              : pending
                ? "Saving…"
                : null
        }
        onSubmit={() => void save()}
        returnFocus={returnFocus}
      >
        {dialogError && <FailureAlert size="compact" failure={dialogError} />}
        <fieldset disabled={pending}>
          <FieldGroup>
            <Field>
              <FieldLabel htmlFor={`${formId}-type`}>Type</FieldLabel>
              <Select
                value={draft.kind}
                onValueChange={(value) => {
                  if (value in typeNames)
                    setDraft((previous) => ({
                      ...previous,
                      kind: value as EvidenceInput["kind"],
                    }));
                }}
              >
                <SelectTrigger id={`${formId}-type`} className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    {Object.entries(typeNames).map(([key, label]) => (
                      <SelectItem key={key} value={key}>
                        {label}
                      </SelectItem>
                    ))}
                  </SelectGroup>
                </SelectContent>
              </Select>
            </Field>
            <Field>
              <FieldLabel htmlFor={`${formId}-name`}>Name</FieldLabel>
              <Input
                id={`${formId}-name`}
                required
                placeholder="e.g. Integration branch"
                value={draft.name}
                onChange={(event) => {
                  const name = event.target.value;
                  setDraft((previous) => ({ ...previous, name }));
                }}
              />
            </Field>
            <Field>
              <FieldLabel htmlFor={`${formId}-value`}>
                {valueLabels[draft.kind]}
              </FieldLabel>
              <Textarea
                id={`${formId}-value`}
                className={
                  draft.kind === "pull_request" ? "min-h-20" : undefined
                }
                required
                value={draft.value}
                onChange={(event) => {
                  const value = event.target.value;
                  setDraft((previous) => ({ ...previous, value }));
                }}
              />
            </Field>
          </FieldGroup>
        </fieldset>
      </DialogShell>
    </>
  );
}
