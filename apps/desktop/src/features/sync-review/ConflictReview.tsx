import { instructionModes } from "@/features/instructions/mode-copy";
import { Fragment, useEffect, useId, useMemo, useRef, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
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
import { g } from "@/lib/wire-guard";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { FieldValue } from "./FieldValue";
import { conflictLabel, dayTime, syncRecordTitle } from "./labels";
import { useConflicts } from "./use-conflicts";
import { useRequestIds } from "./use-request-ids";
import { foldLines } from "./text-diff";
import "../sync/review-dialogs.css";
import "./sync-review.css";

type Choice = Resolution["choice"];

const classificationSchema = g.object({
  chosen: g.string().nullable(),
  alias: g.tuple([g.string(), g.string()]).nullable(),
});

function classificationText(
  value: string,
  setup: ReturnType<typeof useWorkflowSetup>["value"],
) {
  if (!value) return "No type";
  try {
    const { chosen, alias } = classificationSchema.parse(JSON.parse(value));
    const type =
      chosen &&
      (setup?.ticket_types.find(({ id }) => id === chosen) ??
        setup?.deleted_ticket_types?.find(({ id }) => id === chosen));
    return (
      (type && type.name) ||
      alias?.[1] ||
      (chosen ? "Unavailable ticket type" : "No type")
    );
  } catch {
    return "Unavailable ticket type";
  }
}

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
      return "Saved agent guide";
  }
  return undefined;
}

/**
 * The comparison of a record's conflicting fields: this desktop's value beside
 * the other desktop's, one choice per field. This desktop's value is selected
 * to begin with because it is the one kept until the person decides.
 */
export function ConflictReview({
  conflict: opened,
  onClose,
  onResolved,
}: {
  conflict: ConflictSummary;
  onClose: () => void;
  onResolved?: (resolved: ConflictSummary) => void | Promise<void>;
}) {
  const ids = useId();
  // The record on screen: the one opened, or one the arrows moved to.
  const [summary, setSummary] = useState(opened);
  const { kind, id } = summary;
  // Choices and edits are kept by record, so moving away keeps them.
  const record = `${kind}:${id}`;
  const [full, setFull] = useState<Record<string, boolean>>({});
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
  const choiceOf = (field: string): Choice =>
    choices[`${record}:${field}`] ?? "local";
  const at = conflicts.findIndex(
    (item) => item.kind === kind && item.id === id,
  );
  const previous = at > 0 ? conflicts[at - 1] : undefined;
  const next = at >= 0 ? conflicts[at + 1] : undefined;
  function show(other: ConflictSummary) {
    setSummary(other);
    setConflict(null);
    setError("");
    setRefreshRequired(false);
    setWasListed(false);
  }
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
          ? {
              field,
              choice,
              value: drafts[`${record}:${field}`] ?? "",
              detected_at,
            }
          : { field, choice, detected_at };
      },
    );
    try {
      await syncReview.resolve(
        { kind, id },
        resolutions,
        requestId(resolutions),
      );
      await onResolved?.(summary);
      if (next) {
        show(next);
        saving.current = false;
        setBusy(false);
      } else onClose();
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
      const fresh = await syncReview.conflict({ kind, id });
      setConflict(fresh);
      setRefreshRequired(false);
      // A side was picked on a value that is no longer the one shown. Other
      // values, and other records, keep their picks.
      const stale = new Set(
        (conflict?.fields ?? [])
          .filter(
            (old) =>
              !fresh.fields.some(
                (now) =>
                  now.field === old.field &&
                  now.local === old.local &&
                  now.remote === old.remote &&
                  now.detected_at === old.detected_at,
              ),
          )
          .map(({ field }) => `${record}:${field}`),
      );
      setChoices((made) =>
        Object.fromEntries(
          Object.entries(made).filter(
            ([key, choice]) => choice === "edited" || !stale.has(key),
          ),
        ),
      );
      // Every edit is kept above, so the person is told it survived.
      const edited = Object.values(choices).includes("edited");
      setError(
        `The values changed during review. ${edited ? "Your edit is still here. " : ""}Check both versions and save again.`,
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
      await onResolved?.(summary);
    }
  }
  const now = new Date();
  const fields = useMemo(() => {
    if (!conflict || withdrawn) return [];
    return conflict.fields.map((entry) => {
      const { field, local, remote } = entry;
      const body = field === "body" || field.endsWith(":body");
      const foldable =
        body && Boolean(foldLines(local, remote) || foldLines(remote, local));
      return { ...entry, body, foldable };
    });
  }, [conflict, withdrawn]);
  const hasClassification = fields.some(
    ({ field }) => field === "ticket_classification",
  );
  const setup = useWorkflowSetup(hasClassification).value;
  const devices = [...new Set(fields.map((field) => field.remote_device))];
  // With three fields or more, one press picks a whole column.
  const columnPick = (side: "local" | "remote", device: string) =>
    fields.length >= 3 && (
      <button
        type="button"
        className="sync-use-all"
        aria-label={`Use all from ${device}`}
        disabled={busy}
        onClick={() =>
          setChoices({
            ...choices,
            ...Object.fromEntries(
              fields.map(({ field }) => [`${record}:${field}`, side]),
            ),
          })
        }
      >
        Use all
      </button>
    );
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Review changes"
      description={[summary.reference, syncRecordTitle(summary)]
        .filter(Boolean)
        .join(" · ")}
      primaryLabel={
        refreshRequired ? "Refresh comparison" : next ? "Save and next" : "Save"
      }
      cancelLabel={withdrawn ? "Close" : "Later"}
      blockedReason={
        withdrawn ? "" : conflict ? null : error ? "" : "Loading both versions…"
      }
      footerNote="This desktop keeps its version until you save or a newer change arrives."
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
      {at >= 0 && conflicts.length > 1 && (
        <div className="sync-nav">
          <span className="sync-nav-count">
            {at + 1} of {conflicts.length}
          </span>
          <IconButton
            type="button"
            label="Previous record"
            size="icon-compact"
            disabled={busy || !previous}
            onClick={() => previous && show(previous)}
          >
            <DesktopIcon
              name="ChevronRight"
              size={16}
              className="-scale-x-100"
            />
          </IconButton>
          <IconButton
            type="button"
            label="Next record"
            size="icon-compact"
            disabled={busy || !next}
            onClick={() => next && show(next)}
          >
            <DesktopIcon name="ChevronRight" size={16} />
          </IconButton>
        </div>
      )}
      {!conflict && !error && !withdrawn && (
        <span className="sync-compare-wait" />
      )}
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
            {columnPick("local", "this desktop")}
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
            {columnPick("remote", devices.join(", "))}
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
            const { field, remote_device, body, foldable } = entry;
            const local =
              field === "ticket_classification"
                ? classificationText(entry.local, setup)
                : entry.local;
            const remote =
              field === "ticket_classification"
                ? classificationText(entry.remote, setup)
                : entry.remote;
            const label = conflictLabel(kind, entry, now);
            const choice = choiceOf(field);
            const key = `${record}:${field}`;
            const unfolded = full[key] ?? false;
            const comparison = unfolded ? "full" : "folded";
            const unfold = foldable && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() => setFull({ ...full, [key]: !unfolded })}
              >
                {unfolded ? "Show only the differences" : "Show the full text"}
              </Button>
            );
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
                      setChoices({
                        ...choices,
                        [`${record}:${field}`]: value as Choice,
                      })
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
                            comparison={comparison}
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
                            comparison={comparison}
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
                              value={drafts[key] ?? ""}
                              disabled={busy}
                              onChange={(event) =>
                                setDrafts({
                                  ...drafts,
                                  [key]: event.target.value,
                                })
                              }
                            />
                            {unfold && <div>{unfold}</div>}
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
                                  [key]: choice === "remote" ? remote : local,
                                });
                                setChoices({ ...choices, [key]: "edited" });
                              }}
                            >
                              <DesktopIcon name="Pencil" size="inherit" />
                              Edit instead
                            </Button>
                            {unfold}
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
