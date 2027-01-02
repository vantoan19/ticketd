import { useEffect, useRef, useState } from "react";
import { AttachmentThumbnail } from "@/features/attachments/AttachmentThumbnail";
import type { Attachment } from "@/lib/api/attachments";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import {
  artifacts,
  artifactTypes,
  type ArtifactSaveOptions,
  type ArtifactSource,
  type ArtifactType,
  type ArtifactView,
} from "@/lib/api/artifacts";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";
import { fileIcon, kindLabel, typeNames } from "./artifact-words";
import "./artifacts.css";
import "./artifact-dialog.css";

/** "Spreadsheet" when every related Artifact is one, else "Artifact". */
const relatedKind = (related: ArtifactSaveOptions["continuations"]) =>
  new Set(related.map((each) => each.artifact_type)).size === 1
    ? typeNames[related[0]!.artifact_type]
    : "Artifact";

/** Save one File as a new Artifact, or as the next version of a related one. */
export function SaveArtifactDialog({
  source,
  picture,
  onClose,
  onSaved,
  onConflict,
}: {
  source: ArtifactSource;
  /** The kept File being saved, for its picture. */
  picture?: Attachment | undefined;
  onClose: () => void;
  onSaved: (view: ArtifactView) => void;
  /** A newer version took current: the save is kept as `draftId`. */
  onConflict: (view: ArtifactView, draftId: string, baseId: string) => void;
}) {
  const wrote = useWrote();
  const [options, setOptions] = useState<ArtifactSaveOptions>();
  const [type, setType] = useState<ArtifactType>();
  const [title, setTitle] = useState("");
  // The record a Chat's File is also linked to; none unless chosen.
  const [linked, setLinked] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [attempt, setAttempt] = useState(0);
  // A retry of the same action is the same request.
  const requests = useRef(new Map<string, string>());
  const requestFor = (action: string) => {
    const known = requests.current.get(action);
    if (known) return known;
    const made = crypto.randomUUID();
    requests.current.set(action, made);
    return made;
  };
  useEffect(() => {
    let active = true;
    void artifacts.saveOptions(source).then(
      (value) => active && setOptions(value),
      (reason: unknown) =>
        active && setFailure(describeFailure(reason, "read this File")),
    );
    return () => {
      active = false;
    };
  }, [source, attempt]);
  async function run(action: () => Promise<ArtifactView | null>) {
    setBusy(true);
    setFailure(null);
    try {
      const view = await action();
      await wrote();
      if (view) onSaved(view);
    } catch (reason) {
      setFailure(describeFailure(reason, "save this Artifact"));
      setBusy(false);
    }
  }
  const chosen = type ?? options?.suggested_type ?? "file";
  const link = options?.links.find((each) => each.record === linked);
  // What a separate Artifact could be called: the File's name without its version.
  const stem = options?.filename
    .replace(/\.[^.]+$/, "")
    .replace(/([-_ ](v?\d+|final|first|draft|copy))+$/i, "");
  const suggested =
    options?.continuations.length && stem
      ? `${stem[0]!.toUpperCase()}${stem.slice(1)} alternative`
      : undefined;
  const titleField = useRef<HTMLInputElement>(null);
  const fromChat =
    source.kind === "chat_file" || source.kind === "step_picture";
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      variant="centered"
      size="sm"
      title="Save as Artifact"
      initialFocus={titleField}
      primaryLabel="Save new"
      blockedReason={options && title.trim() ? null : ""}
      busy={busy}
      footerLeading={
        !fromChat ? (
          <Button
            type="button"
            variant="ghost-foreground"
            size="sm"
            onClick={onClose}
          >
            <DesktopIcon name="Paperclip" />
            Keep as File
          </Button>
        ) : undefined
      }
      error={
        failure && (
          <FailureAlert
            size="compact"
            failure={failure}
            {...(!options && {
              onRetry: () => {
                setFailure(null);
                setAttempt((value) => value + 1);
              },
            })}
          />
        )
      }
      onSubmit={() =>
        void run(() =>
          artifacts.save(requestFor(`new ${chosen} ${title} ${linked}`), {
            title: title.trim(),
            artifact_type: chosen,
            source,
            link: link ? { kind: link.kind, record: link.record } : null,
          }),
        )
      }
    >
      <div className="artifact-modal">
        {options && (
          <div className="artifact-save-source">
            <span className="artifact-thumb" aria-hidden="true">
              {picture ? (
                <AttachmentThumbnail file={picture} size="navigator" />
              ) : (
                <DesktopIcon name={fileIcon(options.filename)} size={20} />
              )}
            </span>
            <b>
              {options.filename} · {kindLabel("file", options.filename)}
            </b>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <button type="button" className="artifact-pick is-fact">
                  <span className="sr-only">Artifact type: </span>
                  {typeNames[chosen]}
                  <DesktopIcon name="ChevronDown" size={12} />
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuRadioGroup
                  value={chosen}
                  onValueChange={(value) => setType(value as ArtifactType)}
                >
                  {artifactTypes.map((each) => (
                    <DropdownMenuRadioItem key={each} value={each}>
                      {typeNames[each]}
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        )}
        {options?.owner && (
          <p className="artifact-save-note">
            {[
              fromChat
                ? `This Chat is linked to ${options.owner}.`
                : `This File is on ${options.owner}.`,
              options.continuations.length > 0
                ? `Continue a related ${relatedKind(options.continuations)} or save it as a separate Artifact.`
                : "Save it as an Artifact.",
            ].join(" ")}
          </p>
        )}
        {options?.continuations.map((related) => (
          <Button
            key={related.artifact_id}
            type="button"
            variant="edge"
            size="sm"
            busy={busy}
            onClick={() =>
              void run(async () => {
                const saved = await artifacts.addVersion(
                  requestFor(`next ${related.artifact_id}`),
                  related.artifact_id,
                  related.current_version_id,
                  source,
                );
                if (saved.status === "conflict" && saved.draft_version_id) {
                  await wrote();
                  onConflict(
                    saved.view,
                    saved.draft_version_id,
                    related.current_version_id,
                  );
                  return null;
                }
                return saved.view;
              })
            }
          >
            <DesktopIcon name="History" />
            New version of {related.title}
          </Button>
        ))}
        <label className="artifact-field">
          Artifact title
          <Input
            ref={titleField}
            placeholder={suggested}
            value={title}
            onChange={(event) => setTitle(event.target.value)}
          />
        </label>
        {options?.links.map((each) => (
          <label key={each.record} className="artifact-save-link">
            <input
              type="checkbox"
              checked={linked === each.record}
              onChange={(event) =>
                setLinked(event.target.checked ? each.record : undefined)
              }
            />
            Link to {each.label}
          </label>
        ))}
      </div>
    </DialogShell>
  );
}
