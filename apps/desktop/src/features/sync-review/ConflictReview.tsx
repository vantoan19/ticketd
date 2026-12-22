import { instructionModes } from "@/features/instructions/mode-copy";
import { Fragment, useEffect, useId, useRef, useState } from "react";
import { Pencil } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ChoiceTile, ChoiceTiles } from "@/components/ui/choice-tiles";
import { FailureAlert } from "@/components/ui/failure-alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Textarea } from "@/components/ui/textarea";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  syncReview,
  type Conflict,
  type ConflictField,
  type ConflictSummary,
  type Resolution,
} from "@/lib/sync-review-api";
import { FieldValue } from "./FieldValue";
import { conflictLabel, dayTime } from "./labels";
import { useConflicts } from "./use-conflicts";
import { useRequestIds } from "./use-request-ids";
import "./sync-review.css";

type Choice = Resolution["choice"];

/** The latest known change time, or `otherwise` when none was recorded. */
const latest = (times: (string | null)[], otherwise: string) =>
  times.reduce<string>((a, b) => (b && b > a ? b : a), "") || otherwise;

function choiceDescription(
  kind: ConflictSummary["kind"],
  field: string,
  value: string,
  guideMode: ConflictField["local_guide_mode"],
) {
  if (kind === "document" && field === "instruction_mode")
    return instructionModes.find(({ label }) => label === value)?.description;
  switch (guideMode) {
    case "inherit":
      return "Uses the Workspace’s active guide";
    case "none":
      return "Overrides Workspace default";
    case "guide":
      return "Saved workflow guide";
  }
  return undefined;
}

/**
 * The comparison of a record's conflicting fields: this desktop's value beside
 * the other desktop's, one choice per field. This desktop's value is selected
 * to begin with because it is the one kept until the person decides.
 */
export function ConflictReview({
  conflict: summary,
  onClose,
  onResolved,
}: {
  conflict: ConflictSummary;
  onClose: () => void;
  onResolved?: () => void | Promise<void>;
}) {
  const ids = useId();
  const { kind, id } = summary;
  const [conflict, setConflict] = useState<Conflict | null>(null);
  const [choices, setChoices] = useState<Record<string, Choice>>({});
  // One edit draft per field: two texts can be edited in the same review.
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  // A failure in plain words, or what the review found; shown above the footer.
  const [error, setError] = useState<FailureDescription | string>("");
  const [refreshRequired, setRefreshRequired] = useState(false);
  const [busy, setBusy] = useState(false);
  // Set at once, where `busy` waits for a render: a second submit finds it.
  const saving = useRef(false);
  const requestId = useRequestIds();
  useEffect(() => {
    let active = true;
    syncReview.conflict({ kind, id }).then(
      (loaded) => {
        if (active) setConflict(loaded);
      },
      (reason: unknown) => {
        if (active) setError(describeFailure(reason, "load both versions"));
      },
    );
    return () => {
      active = false;
    };
  }, [kind, id]);
  // A newer change from another desktop can settle the record while this is
  // open. The review then says so in place: it was listed and no longer is.
  const { conflicts } = useConflicts();
  const listed = conflicts.some((item) => item.kind === kind && item.id === id);
  const [wasListed, setWasListed] = useState(false);
  if (listed && !wasListed) setWasListed(true);
  // Not while saving: the person's own save also takes it off the list.
  const withdrawn = wasListed && !listed && !busy;
  // The keyboard starts on the first choice, not on the footer.
  const compare = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (conflict)
      compare.current?.querySelector<HTMLElement>('[role="radio"]')?.focus();
  }, [conflict]);
  const choiceOf = (field: string): Choice => choices[field] ?? "local";
  async function submit() {
    if (!conflict || saving.current) return;
    saving.current = true;
    setBusy(true);
    setError("");
    if (refreshRequired) {
      await reload();
      saving.current = false;
      setBusy(false);
      return;
    }
    const resolutions = conflict.fields.map(
      ({ field, detected_at }): Resolution => {
        const choice = choiceOf(field);
        return choice === "edited"
          ? { field, choice, value: drafts[field] ?? "", detected_at }
          : { field, choice, detected_at };
      },
    );
    try {
      await syncReview.resolve(
        { kind, id },
        resolutions,
        requestId(resolutions),
      );
      await onResolved?.();
      onClose();
    } catch (reason) {
      const failure = toFailure(reason);
      if (failure.code === "review_changed") await reload();
      else setError(describeFailure(failure, "save your choices"));
      saving.current = false;
      setBusy(false);
    }
  }
  /** Shows the values as they are now, after a save found them changed. */
  async function reload() {
    try {
      setConflict(await syncReview.conflict({ kind, id }));
      setRefreshRequired(false);
      // A side was picked on a value that is no longer the one shown.
      setChoices((made) =>
        Object.fromEntries(
          Object.entries(made).filter(([, choice]) => choice === "edited"),
        ),
      );
      setError(
        "The values changed while you were reviewing. Check them and save again.",
      );
    } catch (reason) {
      const failure = toFailure(reason);
      if (failure.code !== "not_found") {
        setRefreshRequired(true);
        setError(describeFailure(failure, "refresh the comparison"));
        return;
      }
      setConflict(null);
      setRefreshRequired(false);
      setError(
        "Nothing is left to review here: the values were settled meanwhile.",
      );
      await onResolved?.();
    }
  }
  const now = new Date();
  const fields = conflict?.fields ?? [];
  const devices = [...new Set(fields.map((field) => field.remote_device))];
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Review changes"
      description={[summary.reference, summary.title]
        .filter(Boolean)
        .join(" · ")}
      primaryLabel={refreshRequired ? "Refresh comparison" : "Save"}
      cancelLabel={withdrawn ? "Close" : "Later"}
      blockedReason={
        withdrawn ? "" : conflict ? null : error ? "" : "Loading both versions…"
      }
      footerNote="This desktop’s version is used until you save or a newer change arrives."
      onSubmit={() => void submit()}
      size="lg"
      busy={busy}
      primaryFirst
      {...(error &&
        !withdrawn && {
          error:
            typeof error === "string" ? (
              error
            ) : (
              <FailureAlert size="compact" failure={error} />
            ),
        })}
    >
      {withdrawn ? (
        <p role="status">
          A newer change settled this while it was open, so nothing is left to
          review.
        </p>
      ) : null}
      {conflict && !withdrawn && (
        <div className="sync-compare" ref={compare}>
          <span className="sync-compare-spacer" />
          <div className="sync-compare-head">
            <strong>This desktop</strong>
            <span>
              {conflict.local_device} ·{" "}
              {dayTime(
                latest(
                  fields.map((field) => field.local_changed_at),
                  conflict.detected_at,
                ),
                now,
              ).replace(/^[TY]/, (letter) => letter.toLowerCase())}
            </span>
          </div>
          <div className="sync-compare-head">
            <strong>{devices.join(", ")}</strong>
            <span>
              {dayTime(
                latest(
                  fields.map((field) => field.remote_changed_at),
                  conflict.detected_at,
                ),
                now,
              )}
            </span>
          </div>
          {fields.map((entry) => {
            const { field, local, remote, remote_device } = entry;
            const label = conflictLabel(kind, entry, now);
            const body = field === "body" || field.endsWith(":body");
            const choice = choiceOf(field);
            return (
              <Fragment key={field}>
                <div className="sync-compare-field" id={`${ids}-${field}`}>
                  {label}
                </div>
                {/* One ChoiceTiles group per field: this desktop's value
                    beside the other one (set SR-10). */}
                <div className="sync-compare-choices">
                  <ChoiceTiles
                    aria-labelledby={`${ids}-${field}`}
                    value={choice}
                    disabled={busy}
                    onValueChange={(value) =>
                      setChoices({ ...choices, [field]: value as Choice })
                    }
                  >
                    <ChoiceTile
                      value="local"
                      description={choiceDescription(
                        kind,
                        field,
                        local,
                        entry.local_guide_mode,
                      )}
                      aria-label={`${label} from this desktop${body ? "" : `: ${local || "empty"}`}`}
                      title={
                        <>
                          <span
                            className="sync-compare-device"
                            aria-hidden="true"
                          >
                            This desktop · {conflict.local_device}
                          </span>
                          <FieldValue
                            field={field}
                            value={local}
                            against={remote}
                            imagePng={entry.local_image_png}
                          />
                        </>
                      }
                    />
                    <ChoiceTile
                      value="remote"
                      description={choiceDescription(
                        kind,
                        field,
                        remote,
                        entry.remote_guide_mode,
                      )}
                      aria-label={`${label} from ${remote_device}${body ? "" : `: ${remote || "empty"}`}`}
                      title={
                        <>
                          <span
                            className="sync-compare-device"
                            aria-hidden="true"
                          >
                            {remote_device}
                          </span>
                          <FieldValue
                            field={field}
                            value={remote}
                            against={local}
                            imagePng={entry.remote_image_png}
                          />
                        </>
                      }
                    />
                    {body && choice === "edited" && (
                      <ChoiceTile
                        value="edited"
                        className="col-span-full"
                        aria-label={`Your edited ${label.toLowerCase()}`}
                        title="Your edit"
                      />
                    )}
                  </ChoiceTiles>
                  {body &&
                    kind !== "automation" &&
                    kind !== "ticket_tag_layout" && (
                      <div className="sync-result">
                        {choice === "edited" ? (
                          <>
                            <Textarea
                              autoFocus
                              aria-label={`Edited ${label.toLowerCase()}`}
                              value={drafts[field] ?? ""}
                              disabled={busy}
                              onChange={(event) =>
                                setDrafts({
                                  ...drafts,
                                  [field]: event.target.value,
                                })
                              }
                            />
                          </>
                        ) : (
                          <div>
                            <Button
                              type="button"
                              variant="ghost"
                              size="sm"
                              disabled={busy}
                              onClick={() => {
                                // The edit starts from the side that was selected.
                                setDrafts({
                                  ...drafts,
                                  [field]: choice === "remote" ? remote : local,
                                });
                                setChoices({ ...choices, [field]: "edited" });
                              }}
                            >
                              <Pencil />
                              Edit instead
                            </Button>
                          </div>
                        )}
                      </div>
                    )}
                </div>
              </Fragment>
            );
          })}
        </div>
      )}
    </DialogShell>
  );
}
