import { useEffect, useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  attachments,
  type DriveAccess,
  type DriveConfiguration,
  type DriveCopyInspection,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { DriveSetupNotice } from "./DriveSetupNotice";
import { PreviewState } from "./PreviewState";
import type { FileFamily } from "./file-words";

const headings = {
  unconfigured: "Google Drive setup is required",
  reauthorize: "Reconnect to Google Drive",
  select_file: "Allow ticketd to access this file",
  permission_denied: "Drive permission denied",
  missing: "This file is in Drive trash",
  inaccessible_or_missing: "Access or availability is uncertain",
  offline: "Google Drive is unavailable",
  rate_limited: "Google Drive is rate limited",
  unsupported: "This Drive content is unsupported",
  invalid_response: "Drive access could not be verified",
  cancelled: "Drive selection cancelled",
  uncertain: "Drive access could not be verified",
} as const;

export function DriveAccessRecovery({
  id,
  onRefresh,
  uploadedCopy = false,
  copy = null,
  renderContent,
  family = "file",
  label = "DRIVE ↗",
}: {
  id: string;
  onRefresh: () => void;
  uploadedCopy?: boolean;
  copy?: DriveCopyInspection | null;
  renderContent?: (name: string, observation: number) => ReactNode;
  /** The tile's glyph and word ("SHEET ↗"). */
  family?: FileFamily;
  label?: string;
}) {
  const [confirmed, setConfirmed] = useState(0);
  const [access, setAccess] = useState<DriveAccess | null>(null);
  const [configuration, setConfiguration] = useState<DriveConfiguration | null>(
    null,
  );
  const [busy, setBusy] = useState(false);
  const [selecting, setSelecting] = useState(false);
  const [error, setError] = useState<FailureDescription | null>(null);
  const generation = useRef(0);
  const observation = useRef(0);
  const operation = useRef<string | null>(null);
  useEffect(() => {
    const current = ++generation.current;
    const sequence = ++observation.current;
    void attachments
      .checkDriveReference(id)
      .then((value) => {
        if (
          generation.current === current &&
          observation.current === sequence
        ) {
          setAccess(value);
          if (!value.failure) {
            setConfirmed(sequence);
            onRefresh();
          }
        }
      })
      .catch((reason: unknown) => {
        if (generation.current === current && observation.current === sequence)
          setError(describeFailure(reason, "check Drive access"));
      });
    void attachments
      .driveConfiguration()
      .then((value) => {
        if (generation.current === current) setConfiguration(value);
      })
      .catch((reason: unknown) => {
        if (generation.current === current)
          setError(describeFailure(reason, "read the Drive setup"));
      });
    return () => {
      generation.current += 1;
      if (operation.current)
        void attachments
          .cancelDriveSelection(operation.current)
          .catch(() => {});
      operation.current = null;
    };
  }, [id, onRefresh]);

  async function check(recover: boolean) {
    const current = generation.current;
    const sequence = ++observation.current;
    setBusy(true);
    setSelecting(recover);
    setError(null);
    const operationId = recover ? crypto.randomUUID() : null;
    operation.current = operationId;
    try {
      const result = operationId
        ? await attachments.recoverDriveReference(id, operationId)
        : await attachments.checkDriveReference(id);
      if (generation.current !== current || observation.current !== sequence)
        return;
      setAccess(result);
      if (!result.failure) setConfirmed(sequence);
      if (!result.failure || uploadedCopy) onRefresh();
    } catch (reason) {
      if (generation.current === current)
        setError(
          describeFailure(
            reason,
            recover ? "authorize the file" : "check Drive access",
          ),
        );
    } finally {
      if (generation.current === current) {
        operation.current = null;
        setBusy(false);
        setSelecting(false);
      }
    }
  }

  async function requestAccess() {
    const current = generation.current;
    setBusy(true);
    setError(null);
    try {
      await attachments.open(id);
    } catch (reason) {
      if (generation.current === current)
        setError(describeFailure(reason, "open the file in Drive"));
    } finally {
      if (generation.current === current) setBusy(false);
    }
  }

  const kind = access?.failure?.kind;
  if (access && !kind && !uploadedCopy && confirmed > 0 && renderContent) {
    return (
      <div className="flex h-full min-h-0 w-full min-w-0 flex-col">
        <div className="file-stage-toolbar">
          <span className="file-stage-path">
            Current source in Google Drive
          </span>
          <Button
            variant="ghost"
            size="compact"
            disabled={busy}
            onClick={() => void check(false)}
          >
            Refresh details
          </Button>
        </div>
        {error && <FailureAlert size="compact" failure={error} />}
        {renderContent(access.reference.metadata.name, confirmed)}
      </div>
    );
  }
  const title = copy
    ? {
        changed: "This copy has changed in Drive",
        unchanged: "Uploaded copy · Metadata matches upload",
        unknown: "Original-upload comparison unknown",
        unsupported: "Original-byte download unsupported",
        unavailable: "Uploaded copy unavailable",
      }[copy.status]
    : kind
      ? headings[kind]
      : access
        ? uploadedCopy
          ? "Uploaded copy in Google Drive"
          : "Current source in Google Drive"
        : "Checking Drive access…";
  const sentence =
    copy?.message ??
    access?.failure?.message ??
    (uploadedCopy
      ? "Uploaded copy · Content can change in Drive. Export verifies original bytes; remote content is not cached automatically."
      : "Open the latest version in Google Drive. Changes there appear here when you refresh. The file stays online.");
  return (
    <PreviewState
      family={family}
      label={label}
      title={title}
      sentence={sentence}
      busy={busy}
      role="status"
      action={
        <>
          {(kind === "reauthorize" ||
            kind === "select_file" ||
            kind === "inaccessible_or_missing") && (
            <Button
              size="sm"
              disabled={busy || !configuration?.configured}
              onClick={() => void check(true)}
            >
              {kind === "reauthorize" ? "Reconnect" : "Choose in Google Drive…"}
            </Button>
          )}
          {(kind === "permission_denied" ||
            kind === "inaccessible_or_missing") && (
            <Button
              variant="outline"
              size="sm"
              disabled={busy}
              onClick={() => void requestAccess()}
            >
              Request access in Drive
            </Button>
          )}
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => void check(false)}
          >
            {kind || uploadedCopy ? "Retry" : "Refresh details"}
          </Button>
          {selecting && (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                const currentGeneration = generation.current;
                const operationId = operation.current;
                if (operationId)
                  void attachments
                    .cancelDriveSelection(operationId)
                    .catch((reason: unknown) => {
                      if (generation.current === currentGeneration)
                        setError(
                          describeFailure(reason, "cancel the selection"),
                        );
                    });
              }}
            >
              Cancel selection
            </Button>
          )}
        </>
      }
      extra={
        <>
          {uploadedCopy && (
            <p className="attachment-hint">
              Content is read-only in ticketd. Open it in Drive to edit.
            </p>
          )}
          {(kind === "permission_denied" ||
            kind === "inaccessible_or_missing") && (
            <p className="attachment-hint">
              Open in Drive and request access from its owner, then retry.
              ticketd does not change sharing.
            </p>
          )}
          {kind === "select_file" && (
            <p className="attachment-hint">
              Access applies only to the file you choose.
            </p>
          )}
          {configuration && <DriveSetupNotice configuration={configuration} />}
          <small className="attachment-hint">
            Your saved details and links stay in place.
          </small>
          {error && <FailureAlert size="compact" failure={error} />}
        </>
      }
    />
  );
}
