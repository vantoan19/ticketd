import { useEffect, useId, useRef, useState } from "react";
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
import { formatSize } from "@/features/attachments/format-size";
import { plural } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { artifactCleanupRead } from "./history-reads";
import { authorName, protectedBecause, savedAgo } from "./history-words";
import "./history.css";
import "../artifact-dialog.css";

const named = (names: string[]) =>
  names.join(", ").replace(/, ([^,]*)$/, " and $1");

/**
 * Choose old versions to release, then confirm what is removed for good. The
 * Workspace checks again when it is confirmed.
 */
export function CleanupDialog({
  view,
  versions,
  onReleased,
  onClose,
}: {
  view: ArtifactView;
  versions: ArtifactVersionSummary[];
  onReleased: (versionIds: string[]) => void;
  onClose: () => void;
}) {
  const wrote = useWrote();
  const now = useNow();
  const id = useId();
  const cleanup = useRead(artifactCleanupRead, view.id);
  const [selected, setSelected] = useState<string[]>([]);
  const [confirming, setConfirming] = useState(false);
  const [size, setSize] = useState<number>();
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const request = useRef<string>(undefined);

  const rows = [...(cleanup.value?.versions ?? [])].reverse();
  const chosen = rows.filter(
    (row) => row.status === "eligible" && selected.includes(row.version_id),
  );
  /** What a draft was based on; it can carry the number of a saved version. */
  const draftOf = (id: string) =>
    versions.find((each) => each.id === id)?.draft_base ?? null;
  const names = [...chosen]
    .sort((a, b) => a.number - b.number)
    .map((row) => {
      const base = draftOf(row.version_id);
      return base === null ? `v${row.number}` : `the draft based on v${base}`;
    });
  const ids = chosen.map((row) => row.version_id);
  /** Every version is protected, so there is nothing to continue to. */
  const nothing =
    cleanup.value !== undefined &&
    rows.every((row) => row.status !== "eligible");
  const key = ids.join(" ");
  useEffect(() => {
    if (!confirming) return;
    let active = true;
    void artifacts.releaseSize(view.id, key.split(" ")).then(
      (bytes) => active && setSize(bytes),
      (reason: unknown) =>
        active && setFailure(describeFailure(reason, "measure these versions")),
    );
    return () => {
      active = false;
    };
  }, [confirming, view.id, key]);

  async function release() {
    setBusy(true);
    setFailure(null);
    request.current ??= crypto.randomUUID();
    try {
      const outcome = await artifacts.release(request.current, view.id, ids);
      await wrote();
      if (outcome.status === "released") {
        onReleased(ids);
        return onClose();
      }
      setRefused(true);
      setConfirming(false);
      setSelected([]);
    } catch (reason) {
      setFailure(describeFailure(reason, "remove these versions"));
    }
    setBusy(false);
  }

  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      variant="centered"
      size="sm"
      title={
        confirming
          ? `Remove ${plural(names.length, "version")}?`
          : "Clean up old versions"
      }
      primaryLabel={confirming ? "Remove" : nothing ? null : "Continue"}
      primaryVariant={confirming ? "destructive" : "default"}
      cancelLabel={confirming ? "Keep versions" : nothing ? "Close" : "Cancel"}
      blockedReason={chosen.length ? null : ""}
      busy={busy}
      error={
        failure ? (
          <FailureAlert size="compact" failure={failure} />
        ) : cleanup.failure && !cleanup.value ? (
          <FailureAlert
            size="compact"
            failure={cleanup.failure}
            onRetry={cleanup.retry}
          />
        ) : refused ? (
          "These versions are protected now. Nothing was removed."
        ) : undefined
      }
      onSubmit={() => {
        if (confirming) void release();
        else {
          request.current = undefined;
          setRefused(false);
          setFailure(null);
          setSize(undefined);
          setConfirming(true);
        }
      }}
    >
      {confirming ? (
        <div className="version-say artifact-modal">
          <p>
            {named(names).replace(/^the/, "The")} of {view.title} will be
            removed for good. {names.length === 1 ? "It" : "They"} can’t be
            opened or restored again.
          </p>
          <p className="version-sub" role="status">
            {size === undefined
              ? "Measuring the space…"
              : size === 0
                ? "No space is freed: other versions or records keep the same Files."
                : `Frees up to ${formatSize(size)} once storage cleanup clears the Files that nothing else keeps.`}
          </p>
        </div>
      ) : (
        <div className="artifact-modal">
          <ul className="version-cleanup" aria-label="Versions">
            {rows.map((row) => {
              const version = versions.find(
                (each) => each.id === row.version_id,
              );
              const eligible = row.status === "eligible";
              const reason = `${id}-${row.version_id}`;
              return (
                <li key={row.version_id}>
                  <label data-kept={!eligible || undefined}>
                    <input
                      type="checkbox"
                      disabled={!eligible}
                      aria-describedby={reason}
                      checked={eligible && selected.includes(row.version_id)}
                      onChange={(event) =>
                        setSelected((current) =>
                          event.target.checked
                            ? [...current, row.version_id]
                            : current.filter((each) => each !== row.version_id),
                        )
                      }
                    />
                    <span>
                      <b>
                        {version && version.draft_base !== null
                          ? `Draft based on v${version.draft_base}`
                          : `v${row.number}`}
                        {version?.note && ` · ${version.note}`}
                      </b>
                      <span id={reason}>
                        {eligible
                          ? version &&
                            `${authorName(version.saved_by)} · ${savedAgo(version.saved_at, now)}`
                          : protectedBecause(row)}
                      </span>
                    </span>
                  </label>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </DialogShell>
  );
}
