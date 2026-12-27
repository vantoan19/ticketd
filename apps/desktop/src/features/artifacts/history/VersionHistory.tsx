import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import type { ArtifactAttempt } from "@/lib/api/artifact-attempts";
import type { ArtifactVersionSummary, ArtifactView } from "@/lib/api/artifacts";
import { useNow } from "@/lib/use-now";
import { useRead } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "../artifact-reads";
import { followsCurrent } from "../artifact-words";
import { MissingFiles } from "../MissingFiles";
import type { MissingFilesTry } from "../use-missing-files";
import { unfinishedSentence } from "../writing/writing-words";
import { artifactCleanupRead } from "./history-reads";
import type { HistoryDialog } from "./HistoryDialogs";
import {
  approvalNote,
  authorName,
  byDay,
  MANY_VERSIONS,
  possessive,
  savedAgo,
  tellApart,
  type VersionGroup,
} from "./history-words";
import { VersionRow } from "./VersionRow";
import "./history.css";

const countWords = ["Two", "Three", "Four", "Five"];

type HistoryItem = {
  saved_at: string;
  number: number;
  by: string | null;
  approved: boolean;
  version: ArtifactVersionSummary | null;
  attempt: ArtifactAttempt | null;
};

/** Every version of the open Artifact, and what can be done with the shown one. */
export function VersionHistory({
  view,
  missingFiles,
  onVersion,
  onDialog,
  onSend,
  narrow,
  onClose,
  attempts,
  shownAttempt,
  onAttempt,
}: {
  view: ArtifactView;
  /** What was started and not finished, or is being written. */
  attempts: ArtifactAttempt[];
  shownAttempt: string | null;
  onAttempt: (id: string) => void;
  missingFiles: MissingFilesTry;
  onVersion: (version: string | null) => void;
  onDialog: (dialog: HistoryDialog) => void;
  /** Puts the shown version into a Chat draft. */
  onSend: () => void;
  /** The panel covers the whole page, so it takes focus. */
  narrow: boolean;
  onClose: () => void;
}) {
  const now = useNow();
  const versions = useRead(artifactVersionsRead, view.id);
  const cleanup = useRead(artifactCleanupRead, view.id);
  const [show, setShow] = useState("All");
  const [unfolded, setUnfolded] = useState(false);
  const all = versions.value ?? [];
  const byId = new Map(all.map((version) => [version.id, version]));

  const current = all.find((version) => version.current);
  const contenders = all.filter((version) => version.contender);
  const base = all.find((version) => version.shared_base);
  const passed = (current?.passed_over ?? [])
    .map((id) => byId.get(id))
    .filter((version) => version !== undefined);
  const drafts = all.filter((version) => version.draft_base !== null);
  const listed = all.filter(
    (version) =>
      !version.contender &&
      !version.shared_base &&
      version.draft_base === null &&
      !passed.includes(version),
  );
  const shown = byId.get(view.version_id);
  const writing = attempts.find((each) => each.id === shownAttempt);
  const incomplete = view.files.some((file) => file.missing !== null);
  const unfinished = attempts.filter((each) => each.state === "unfinished");
  const items: HistoryItem[] = [
    ...listed.map((version) => ({
      saved_at: version.saved_at,
      number: version.number,
      by: version.saved_by,
      approved: version.approvals.length > 0,
      version,
      attempt: null,
    })),
    ...unfinished.map((attempt) => ({
      saved_at: attempt.last_activity_at,
      number: attempt.number,
      by: attempt.agent,
      approved: false,
      version: null,
      attempt,
    })),
  ];
  // Versions keep the order they are read in; an attempt stands at its number.
  if (unfinished.length) items.sort((a, b) => b.number - a.number);
  const total = all.length + unfinished.length;
  const many = total > MANY_VERSIONS;
  const authors = [
    ...new Set([
      ...all.map((each) => authorName(each.saved_by)),
      ...unfinished.map((each) => authorName(each.agent)),
    ]),
  ];
  const note = approvalNote(all, view.version_id, now);

  const open = (version: ArtifactVersionSummary) =>
    onVersion(followsCurrent(view, version.id) ? null : version.id);

  const forked = contenders.length > 0;
  const chosen =
    contenders.find((each) => each.id === view.version_id) ?? contenders[0];
  // A version that was not finished can be neither approved nor restored.
  const actionable =
    shown && !shownAttempt && !forked && !incomplete && !shown.removed;
  const approvable =
    actionable && shown.approvals.length === 0 && shown.draft_base === null;
  const restorable = actionable && !shown.current && !passed.includes(shown);

  const unfinishedRow = (attempt: ArtifactAttempt) => (
    <VersionRow
      key={attempt.id}
      number={attempt.number}
      shown={attempt.id === shownAttempt}
      onOpen={() => onAttempt(attempt.id)}
      marks={
        <span className="version-mark is-unfinished">
          <DesktopIcon name="CircleDashed" size={14} />
          Not finished
        </span>
      }
      lines={
        <>
          {attempt.note && <span>{attempt.note}</span>}
          <span className="version-sub">{unfinishedSentence(attempt)}</span>
          <span className="version-sub">
            {authorName(attempt.agent)} ·{" "}
            {savedAgo(attempt.last_activity_at, now)}
          </span>
        </>
      }
    />
  );

  const row = (version: ArtifactVersionSummary) => (
    <VersionRow
      key={version.id}
      number={version.number}
      shown={!shownAttempt && version.id === view.version_id}
      onOpen={() => open(version)}
      marks={
        <>
          {tellApart(version, all) && (
            <span className="version-sub">{tellApart(version, all)}</span>
          )}
          {version.current && <span className="version-sub">Current</span>}
          {version.id === view.version_id && incomplete && (
            <span className="version-mark is-caution">
              <DesktopIcon name="TriangleAlert" size={14} />
              Incomplete
            </span>
          )}
          {version.approvals.length > 0 && (
            <span className="version-mark is-approved">
              <DesktopIcon name="CircleCheck" size={14} />
              Approved
            </span>
          )}
        </>
      }
      lines={
        <>
          {(version.note ?? version.restored_from) !== null && (
            <span>
              {version.note ?? `Restored from v${version.restored_from}`}
            </span>
          )}
          {version.removed && (
            <span className="version-sub">Removed by cleanup</span>
          )}
          <span className="version-sub">
            {authorName(version.saved_by)} · {savedAgo(version.saved_at, now)}
          </span>
        </>
      }
    />
  );

  const itemRow = (item: HistoryItem) =>
    item.version ? row(item.version) : unfinishedRow(item.attempt!);

  const group = ({ label, versions }: VersionGroup<HistoryItem>) =>
    versions.length > 0 && (
      <section key={label} className="version-group">
        <h3>
          {label} <span>{versions.length}</span>
        </h3>
        {versions.map(itemRow)}
      </section>
    );

  const list = () => {
    if (!many) return items.map(itemRow);
    if (show !== "All")
      return group({
        label: show,
        versions: items.filter((item) =>
          show === "Approved"
            ? item.approved
            : show === "Not finished"
              ? item.attempt !== null
              : authorName(item.by) === show,
        ),
      });
    const { recent, older } = byDay(items, now);
    return (
      <>
        {recent.map(group)}
        {older &&
          (unfolded ? (
            group(older)
          ) : (
            <button
              type="button"
              className="artifact-row version-more"
              onClick={() => setUnfolded(true)}
            >
              Show {older.versions.length} more
            </button>
          ))}
      </>
    );
  };

  return (
    <aside
      className="artifacts-details version-history"
      aria-label="Version history"
    >
      <PaneHeader
        title="Version history"
        titleLevel={2}
        actions={
          <>
            {cleanup.value?.versions.some(
              (version) => version.status === "eligible",
            ) && (
              <span className="version-cleanup-open">
                <IconButton
                  label="Clean up old versions"
                  onClick={() => onDialog({ kind: "cleanup" })}
                >
                  <DesktopIcon name="Broom" />
                </IconButton>
              </span>
            )}
            <IconButton
              label="Close Version history"
              autoFocus={narrow}
              onClick={onClose}
            >
              <DesktopIcon name="X" />
            </IconButton>
          </>
        }
      />
      <div className="version-body" data-many={many || undefined}>
        {many ? (
          <div className="version-tools">
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <button type="button" className="artifact-pick is-fact">
                  <span className="sr-only">Show versions: </span>
                  <span className="truncate">
                    {show === "All" ? `All ${total} versions` : show}
                  </span>
                  <DesktopIcon name="ChevronDown" size={13} />
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuRadioGroup value={show} onValueChange={setShow}>
                  {[
                    "All",
                    "Approved",
                    ...(unfinished.length ? ["Not finished"] : []),
                    ...authors,
                  ].map((each) => (
                    <DropdownMenuRadioItem key={each} value={each}>
                      {each}
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        ) : (
          <p className="version-name">{view.title}</p>
        )}
        {versions.failure && !versions.value && (
          <FailureState failure={versions.failure} onRetry={versions.retry} />
        )}
        {forked && chosen && (
          <div className="version-fork">
            <p>
              {`${countWords[contenders.length - 2] ?? contenders.length} handoffs started from v${base?.number}. Choose one to continue. ${contenders.length === 2 ? "Both" : "All"} stay in history.`}
            </p>
            {contenders.map((version) => (
              <VersionRow
                key={version.id}
                number={version.number}
                shown={version.id === view.version_id}
                onOpen={() => onVersion(version.id)}
                shownSize={14}
                marks={
                  <span>
                    {authorName(version.saved_by)}
                    {version.device && ` · ${version.device}`}
                  </span>
                }
                lines={version.note && <span>{version.note}</span>}
              />
            ))}
            {base && (
              <button
                type="button"
                className="artifact-row"
                aria-current={base.id === view.version_id ? "true" : undefined}
                onClick={() => onVersion(base.id)}
              >
                <DesktopIcon name="GitBranch" />
                <span className="artifact-row-name">
                  Shared base · v{base.number}
                </span>
              </button>
            )}
            <Button
              size="control"
              disabled={chosen.id !== view.version_id}
              onClick={() => onDialog({ kind: "choose", version: chosen })}
            >
              Continue with {possessive(chosen.saved_by)} v{chosen.number}
            </Button>
          </div>
        )}
        {drafts.map((draft) => (
          <button
            key={draft.id}
            type="button"
            className="artifact-row"
            onClick={() =>
              onDialog({ kind: "newer", draftId: draft.id, reopened: true })
            }
          >
            <DesktopIcon name="FilePen" />
            <span className="artifact-row-name">
              Saved draft · v{draft.draft_base}
            </span>
            <DesktopIcon name="ArrowUpRight" size={14} />
          </button>
        ))}
        {current && passed[0] && (
          <div className="version-notice">
            <p>Continuing from {possessive(current.saved_by)} handoff.</p>
            <Button
              variant="edge"
              size="control"
              aria-pressed={view.version_id === passed[0].id}
              onClick={() => onVersion(passed[0]!.id)}
            >
              <DesktopIcon name="GitBranch" />
              Open {possessive(passed[0].saved_by)} v{passed[0].number}
            </Button>
          </div>
        )}
        {list()}
        {note && <p className="version-note">{note}</p>}
        {incomplete && (
          <>
            <MissingFiles view={view} files={missingFiles} />
            <p className="version-note">
              Approval and restore wait for the complete version.
            </p>
          </>
        )}
      </div>
      {(shown || writing) && (
        <div className="version-foot">
          <Button
            variant="edge"
            size="control"
            disabled={writing !== undefined}
            title={writing && "Only a saved version can be sent."}
            onClick={onSend}
          >
            <DesktopIcon name="Send" />
            Send v{(writing ?? shown)!.number} to Chat
          </Button>
          {approvable && (
            <Button
              variant="edge"
              size="control"
              onClick={() => onDialog({ kind: "approve", version: shown })}
            >
              <DesktopIcon name="CircleCheck" />
              Approve v{shown.number}…
            </Button>
          )}
          {restorable && (
            <Button
              size="control"
              onClick={() => onDialog({ kind: "restore", version: shown })}
            >
              <DesktopIcon name="RotateCcw" />
              Restore v{shown.number} as v{view.next_number}…
            </Button>
          )}
        </div>
      )}
    </aside>
  );
}
