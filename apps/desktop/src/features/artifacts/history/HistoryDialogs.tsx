import { useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  artifacts,
  type ArtifactVersionSummary,
  type ArtifactView,
} from "@/lib/api/artifacts";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "../artifact-reads";
import { ArtifactThumb, type ThumbSource } from "../ArtifactThumb";
import { CleanupDialog } from "./CleanupDialog";
import { authorName, possessive } from "./history-words";
import "./history.css";
import "../artifact-dialog.css";

export type HistoryDialog =
  | { kind: "approve" | "restore" | "choose"; version: ArtifactVersionSummary }
  /** A save that a newer version overtook, kept as `draftId`. */
  | { kind: "newer"; draftId: string; reopened: boolean }
  | { kind: "cleanup" };

/** One change to the Artifact, confirmed: the same request when retried. */
function useConfirmed(action: string) {
  const wrote = useWrote();
  const request = useRef(crypto.randomUUID());
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  async function run<T>(change: (requestId: string) => Promise<T>) {
    setBusy(true);
    setFailure(null);
    try {
      const result = await change(request.current);
      await wrote();
      return result;
    } catch (reason) {
      setFailure(describeFailure(reason, action));
      setBusy(false);
      return undefined;
    }
  }
  const alert = failure && <FailureAlert size="compact" failure={failure} />;
  return { run, busy, alert };
}

function Confirm({
  title,
  action,
  label,
  change,
  onDone,
  onClose,
  children,
}: {
  title: string;
  /** What failed, as in "Couldn’t <action>". */
  action: string;
  label: string;
  change: (requestId: string) => Promise<ArtifactView>;
  onDone: (view: ArtifactView) => void;
  onClose: () => void;
  children: ReactNode;
}) {
  const { run, busy, alert } = useConfirmed(action);
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      variant="centered"
      size="sm"
      title={title}
      primaryLabel={label}
      blockedReason={null}
      busy={busy}
      error={alert}
      onSubmit={() => void run(change).then((view) => view && onDone(view))}
    >
      <p className="version-say artifact-modal">{children}</p>
    </DialogShell>
  );
}

/** A newer version took current while the person worked: their save is kept. */
function Newer({
  view,
  cover,
  draftId,
  reopened,
  onVersion,
  onOpenArtifact,
  onClose,
}: {
  view: ArtifactView;
  cover: ThumbSource;
  draftId: string;
  reopened: boolean;
  onVersion: (version: string | null) => void;
  onOpenArtifact: (id: string) => void;
  onClose: () => void;
}) {
  const versions = useRead(artifactVersionsRead, view.id);
  const { run, busy, alert } = useConfirmed("save your draft");
  const [opener] = useState(() => document.activeElement);
  const newest = versions.value?.find((each) => each.current);
  const kept = versions.value?.find((each) => each.id === draftId);
  if (!newest || !kept) return null;
  const picture = (
    <ArtifactThumb
      type={view.artifact_type}
      primary={view.files.find((file) => file.primary)?.filename}
      version={{
        artifactId: view.id,
        versionId: view.version_id,
        member: view.files.find((file) => file.primary)?.name ?? "",
      }}
      thumbnail={cover}
    />
  );
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      variant="centered"
      size="sm"
      title="A newer version is available"
      // Opening this can take the opener off the screen: then the version menu.
      resolveReturnFocus={() =>
        opener?.isConnected && opener !== document.body
          ? null
          : document.querySelector<HTMLElement>(
              ".artifact-bar-button.is-version",
            )
      }
      cancelLabel="Keep draft"
      primaryLabel={`Review v${newest.number}`}
      blockedReason={null}
      busy={busy}
      error={alert}
      onSubmit={() => {
        onVersion(null);
        onClose();
      }}
    >
      <div className="version-newer artifact-modal">
        <p>
          {authorName(newest.saved_by)} saved v{newest.number} while you were
          working on v{kept.draft_base ?? view.number}. Your draft is still
          available.
        </p>
        <div>
          {picture}
          <span>
            <b>
              {view.title} · v{newest.number}
            </b>
            <span>{authorName(newest.saved_by)} · Current</span>
          </span>
        </div>
        <div>
          {picture}
          <span>
            <b>{view.title} · Your draft</b>
            <span>Based on v{kept.draft_base} · Saved separately</span>
          </span>
        </div>
        {reopened && (
          <>
            <Button
              type="button"
              variant="edge"
              size="sm"
              busy={busy}
              onClick={() =>
                void run((request) =>
                  artifacts.saveAlternative(
                    request,
                    view.id,
                    draftId,
                    `${view.title} alternative`,
                  ),
                ).then((saved) => {
                  if (!saved) return;
                  onClose();
                  onOpenArtifact(saved.id);
                })
              }
            >
              <DesktopIcon name="GitBranch" />
              Save as a separate Artifact
            </Button>
            <Button
              type="button"
              variant="edge"
              size="sm"
              busy={busy}
              onClick={() =>
                void run((request) =>
                  artifacts.applyDraft(
                    request,
                    view.id,
                    draftId,
                    view.current_version_id,
                  ),
                ).then((saved) => {
                  if (!saved) return;
                  onClose();
                  onVersion(null);
                })
              }
            >
              <DesktopIcon name="History" />
              Apply to current v{newest.number}
            </Button>
          </>
        )}
      </div>
    </DialogShell>
  );
}

/** The dialog of one history action. Only one is ever open. */
export function HistoryDialogs({
  dialog,
  view,
  cover,
  onVersion,
  onOpenArtifact,
  onClose,
}: {
  dialog: HistoryDialog;
  view: ArtifactView;
  cover: ThumbSource;
  onVersion: (version: string | null) => void;
  onOpenArtifact: (id: string) => void;
  onClose: () => void;
}) {
  const versions = useRead(artifactVersionsRead, view.id);
  // What was current when the person chose: a later save refuses the restore.
  const [expected] = useState(view.current_version_id);
  if (dialog.kind === "cleanup")
    return (
      <CleanupDialog
        view={view}
        versions={versions.value ?? []}
        onReleased={(ids) => {
          // The version on screen is gone, so show the current one.
          if (ids.includes(view.version_id)) onVersion(null);
        }}
        onClose={onClose}
      />
    );
  if (dialog.kind === "newer")
    return (
      <Newer
        view={view}
        cover={cover}
        draftId={dialog.draftId}
        reopened={dialog.reopened}
        onVersion={onVersion}
        onOpenArtifact={onOpenArtifact}
        onClose={onClose}
      />
    );
  const { kind, version } = dialog;
  const done = (next: string | null) => () => {
    onVersion(next);
    onClose();
  };
  if (kind === "approve")
    return (
      <Confirm
        title={`Approve v${version.number}?`}
        action="approve this version"
        label={`Approve v${version.number}`}
        change={(request) => artifacts.approve(request, view.id, version.id)}
        onDone={done(
          version.id === view.current_version_id ? null : version.id,
        )}
        onClose={onClose}
      >
        Record your approval of {view.title} v{version.number}. Later handoffs
        will need a separate review.
      </Confirm>
    );
  if (kind === "restore") {
    const next = view.next_number;
    return (
      <Confirm
        title={`Restore v${version.number}?`}
        action="restore this version"
        label={`Restore as v${next}`}
        change={(request) =>
          artifacts.restore(
            request,
            view.id,
            version.id,
            expected,
          )
        }
        onDone={done(null)}
        onClose={onClose}
      >
        v{version.number} will become v{next}. All intervening versions and
        their discussions stay intact. Approval stays with the original version.
      </Confirm>
    );
  }
  const seen = (versions.value ?? []).filter((each) => each.contender);
  const others = seen.filter((each) => each.id !== version.id);
  return (
    <Confirm
      title={`Continue with ${possessive(version.saved_by)} v${version.number}?`}
      action="continue with this version"
      label="Continue"
      change={(request) =>
        artifacts.choose(
          request,
          view.id,
          version.id,
          seen.map((each) => each.id),
        )
      }
      onDone={done(null)}
      onClose={onClose}
    >
      It becomes the current version of {view.title}.{" "}
      {others.length === 1
        ? `${authorName(others[0]!.saved_by)}’s v${others[0]!.number} stays in history.`
        : "The other handoffs stay in history."}
    </Confirm>
  );
}
