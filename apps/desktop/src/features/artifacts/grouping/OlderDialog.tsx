import { useRef, useState, type RefObject } from "react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  artifactOrganize,
  type ArtifactGroupingResult,
  type ArtifactGroupingUndo,
  type ArtifactOlderFiles,
  type ArtifactOlderGroup,
} from "@/lib/api/artifact-organize";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { olderFilesRead } from "../organize/organize-reads";
import { GroupPreview } from "./GroupPreview";
import { GroupReview } from "./GroupReview";
import {
  choiceOf,
  chosenRows,
  draftOf,
  ready,
  reviewKey,
  type OlderDraft,
} from "./older-draft";
import "./grouping.css";
import "../artifact-dialog.css";

type Stage = "review" | "preview" | "done" | "earlier";

/** What an undo did, in one line per Artifact that could not simply go. */
function Undone({ undo }: { undo: ArtifactGroupingUndo }) {
  const kept = undo.artifacts.filter((artifact) => artifact.status === "kept");
  return (
    <div className="artifact-older-list artifact-modal" role="status">
      {kept.length === 0 && <p>Grouping undone. The Files are as they were.</p>}
      {kept.map((artifact) => (
        <p key={artifact.artifact_id}>
          {artifact.title} stays: {artifact.reason}.
        </p>
      ))}
    </div>
  );
}

/** Review older Files one group at a time; nothing is written before a confirm. */
export function OlderDialog({
  onClose,
  onOpen,
}: {
  onClose: () => void;
  onOpen: (id: string) => void;
}) {
  const read = useRead(olderFilesRead, null);
  // The loading dialog is replaced by the review, so hold who opened it.
  const [opener] = useState(() => ({
    current: document.activeElement as HTMLElement | null,
  }));
  if (!read.value)
    return (
      <DialogShell
        open
        onOpenChange={(open) => !open && onClose()}
        variant="centered"
        size="sm"
        title="Review older files"
        returnFocus={opener}
        primaryLabel={null}
        cancelLabel="Close"
        blockedReason={null}
        onSubmit={onClose}
      >
        <div className="artifact-modal">
          {read.failure ? (
            <FailureState failure={read.failure} onRetry={read.retry} />
          ) : (
            <p role="status">Looking for older files…</p>
          )}
        </div>
      </DialogShell>
    );
  return (
    <Review
      files={read.value}
      opener={opener}
      onClose={onClose}
      onOpen={onOpen}
    />
  );
}

function Review({
  files,
  opener,
  onClose,
  onOpen,
}: {
  files: ArtifactOlderFiles;
  opener: RefObject<HTMLElement | null>;
  onClose: () => void;
  onOpen: (id: string) => void;
}) {
  const wrote = useWrote();
  const firstFile = useRef<HTMLInputElement>(null);
  const statusLine = useStatusLine();
  const [drafts, setDrafts] = useState<Record<string, OlderDraft>>({});
  const [at, setAt] = useState(0);
  // Groups the person has previewed and left for the same confirm.
  const [batch, setBatch] = useState<string[]>([]);
  const [stage, setStage] = useState<Stage>(
    files.groups.length ? "review" : "earlier",
  );
  const [previewed, setPreviewed] = useState<string | null>(null);
  const [result, setResult] = useState<ArtifactGroupingResult | null>(null);
  const [undone, setUndone] = useState<ArtifactGroupingUndo | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [requestId, setRequestId] = useState(() => crypto.randomUUID());

  const group: ArtifactOlderGroup | undefined =
    files.groups[Math.min(at, files.groups.length - 1)];
  const draftFor = (each: ArtifactOlderGroup) =>
    drafts[reviewKey(each)] ?? draftOf(each);
  const draft = group && draftFor(group);
  const chosenGroups = files.groups.filter(
    (each) =>
      batch.includes(reviewKey(each)) ||
      each.proposal.id === group?.proposal.id,
  );

  async function run(change: () => Promise<void>) {
    setBusy(true);
    setFailure(null);
    try {
      await change();
      await wrote();
    } catch (reason) {
      setFailure(describeFailure(reason, "group these Files"));
    }
    setBusy(false);
  }

  const undo = (id: string) =>
    run(async () => {
      setUndone(await artifactOrganize.undo(id));
      setResult(null);
      setStage("earlier");
    });

  const confirm = () =>
    run(async () => {
      const done = await artifactOrganize.group(
        requestId,
        chosenGroups.map((each) => choiceOf(each, draftFor(each))),
      );
      setRequestId(crypto.randomUUID());
      setResult(done);
      setBatch([]);
      setAt(0);
      setStage("done");
      const created = done.groups.filter((each) => each.status === "created");
      if (done.grouping_id && created.length) {
        const grouping = done.grouping_id;
        statusLine.show({
          message:
            created.length === 1
              ? `Files grouped as ${created[0]?.title}`
              : `Files grouped into ${created.length} Artifacts`,
          undo: async () => {
            const { artifacts } = await artifactOrganize.undo(grouping);
            await wrote();
            const kept = artifacts.find((each) => each.status === "kept");
            if (kept)
              statusLine.show({
                message: `${kept.title} stays: ${kept.reason}.`,
              });
          },
        });
      }
    });

  const shell = {
    open: true,
    title: "Review older files",
    variant: "centered",
    size: "sm",
    returnFocus: opener,
    onOpenChange: (open: boolean) => !open && onClose(),
    busy,
    error: failure && <FailureAlert size="compact" failure={failure} />,
  } as const;

  if (stage === "done" && result) {
    const refused = result.groups.filter((each) => each.status === "refused");
    const grouping = result.grouping_id;
    return (
      <DialogShell
        {...shell}
        primaryLabel="Done"
        blockedReason={null}
        cancelLabel="Close"
        onSubmit={onClose}
        footerLeading={
          grouping && (
            <Button
              type="button"
              variant="ghost-foreground"
              size="sm"
              onClick={() => void undo(grouping)}
            >
              Undo grouping
            </Button>
          )
        }
      >
        <div className="artifact-older-list artifact-modal">
          {grouping && (
            <p>
              The original Files stay where they were. Their links open the same
              content.
            </p>
          )}
          {result.groups.map((each) =>
            each.artifact_id ? (
              <Button
                key={each.proposal_id}
                type="button"
                variant="edge"
                size="compact"
                onClick={() => {
                  onOpen(each.artifact_id!);
                  onClose();
                }}
              >
                Open {each.title}
              </Button>
            ) : null,
          )}
          {refused.map((each) => (
            <p key={each.proposal_id} role="alert">
              {each.title} was not grouped: {each.reason}.
            </p>
          ))}
          {refused.length > 0 && files.groups.length > 0 && (
            <Button
              type="button"
              variant="edge"
              size="sm"
              onClick={() => setStage("review")}
            >
              Review again
            </Button>
          )}
        </div>
      </DialogShell>
    );
  }

  if (stage === "earlier" || !group || !draft) {
    const earlier = files.groupings.filter((grouping) =>
      grouping.artifacts.some((each) => !each.undone_at),
    );
    return (
      <DialogShell
        {...shell}
        primaryLabel="Done"
        blockedReason={null}
        onSubmit={onClose}
        cancelLabel="Close"
        footerLeading={
          files.groups.length > 0 && (
            <Button
              type="button"
              variant="ghost-foreground"
              size="sm"
              onClick={() => setStage("review")}
            >
              Back to review
            </Button>
          )
        }
      >
        {undone && <Undone undo={undone} />}
        <div className="artifact-older-list artifact-modal">
          {earlier.length === 0 && !undone && <p>Nothing to review.</p>}
          {earlier.map((grouping) => {
            const names = grouping.artifacts
              .filter((each) => !each.undone_at)
              .map((each) => each.title)
              .join(", ");
            return (
              <div key={grouping.id} className="artifact-older-earlier">
                <span>{names}</span>
                <Button
                  type="button"
                  variant="ghost"
                  size="compact"
                  aria-label={`Undo grouping of ${names}`}
                  onClick={() => void undo(grouping.id)}
                >
                  Undo grouping
                </Button>
              </div>
            );
          })}
        </div>
      </DialogShell>
    );
  }

  const index = files.groups.indexOf(group);
  const many = files.groups.length > 1;
  const move = (to: number) => {
    setAt(to);
    setStage("review");
  };

  // A group that changed since its preview goes back to review.
  if (stage === "preview" && previewed === reviewKey(group))
    return (
      <DialogShell
        {...shell}
        primaryLabel={
          chosenGroups.length > 1
            ? `Confirm ${chosenGroups.length} groups`
            : "Confirm grouping"
        }
        blockedReason={
          chosenGroups.every((each) => ready(draftFor(each))) ? null : ""
        }
        onSubmit={() => void confirm()}
        footerLeading={
          <>
            <Button
              type="button"
              variant="ghost-foreground"
              size="sm"
              onClick={() => setStage("review")}
            >
              Back
            </Button>
            {index < files.groups.length - 1 && (
              <Button
                type="button"
                variant="ghost-foreground"
                size="sm"
                onClick={() => {
                  setBatch((held) => [...new Set([...held, reviewKey(group)])]);
                  move(index + 1);
                }}
              >
                Next group
              </Button>
            )}
          </>
        }
      >
        <GroupPreview group={group} draft={draft} />
      </DialogShell>
    );

  const earlier = files.groupings.some((grouping) =>
    grouping.artifacts.some((each) => !each.undone_at),
  );
  return (
    <DialogShell
      {...shell}
      initialFocus={firstFile}
      primaryLabel={`Preview ${chosenRows(draft).length} files`}
      blockedReason={ready(draft) ? null : ""}
      onSubmit={() => {
        setPreviewed(reviewKey(group));
        setStage("preview");
      }}
      footerLeading={
        (many || earlier) && (
          <>
            {many && (
              <Button
                type="button"
                variant="ghost-foreground"
                size="sm"
                onClick={() => move((index + 1) % files.groups.length)}
              >
                Group {index + 1} of {files.groups.length}
              </Button>
            )}
            {earlier && (
              <Button
                type="button"
                variant="ghost-foreground"
                size="sm"
                onClick={() => setStage("earlier")}
              >
                Grouped earlier
              </Button>
            )}
          </>
        )
      }
    >
      <GroupReview
        key={reviewKey(group)}
        group={group}
        draft={draft}
        firstFile={firstFile}
        onChange={(next) =>
          setDrafts((held) => ({ ...held, [reviewKey(group)]: next }))
        }
      />
    </DialogShell>
  );
}
