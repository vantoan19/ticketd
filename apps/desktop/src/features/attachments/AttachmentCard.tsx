import { useState, type MouseEventHandler, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useVisible } from "@/lib/workspace-reads";
import type { Attachment } from "@/lib/api/attachments";
import type { Availability } from "@/lib/sync-review-api";
import { formatSize } from "./format-size";
import { StatusDot } from "@/components/ui/status-dot";
import { fileType, stateWord } from "./file-words";
import { FileIcon } from "./AttachmentThumbnail";
import { FileCard, FileCardExcerpt, ReportCardStill } from "./FileCard";
import { useMissing } from "./attachment-missing";
import { useDriveType, type DriveType } from "./drive-type";
import { stillKind, useStill } from "./attachment-still";
import { useNearViewport } from "./use-near-viewport";

/** The tile's word: the extension (`LOG`, `P12`), with `↗` for a Drive reference. */
function tileLabel(file: Attachment, drive: DriveType | null) {
  if (drive && file.kind === "external_reference") return `${drive.label} ↗`;
  const dot = file.original_filename.lastIndexOf(".");
  const extension =
    dot > 0 ? file.original_filename.slice(dot + 1).toUpperCase() : "";
  const word = extension && extension.length <= 5 ? extension : "FILE";
  return file.kind === "external_reference" ? `${word} ↗` : word;
}

/**
 * The caption: the app's own type word and the size ("PNG image · 97 KB"). The
 * storage replaces the type word only when the file isn't simply on this
 * computer: "Not downloaded · 3.4 MB", "Quarantined · 2.1 MB".
 */
function cardCaption(
  file: Attachment,
  storage: Availability | undefined,
  pages: number | undefined,
  missing: boolean,
  drive: DriveType | null,
): ReactNode {
  if (file.kind === "external_reference")
    return file.uploaded_copy
      ? "Google Drive · Uploaded copy"
      : drive
        ? `Google Drive · ${drive.word}`
        : "Google Drive";
  const size = formatSize(file.size_bytes);
  if (missing && !stateWord(file))
    return (
      <>
        <StatusDot tone="attention" size={6} className="me-1.5 align-middle" />
        Missing · {size}
      </>
    );
  const lead =
    stateWord(file) ??
    (storage?.state === "downloading"
      ? "Downloading…"
      : storage?.state === "not_downloaded"
        ? "Not downloaded"
        : fileType(file.original_filename).word);
  // A PDF's page count is known once its first page has been read.
  const count = pages ? ` · ${pages} ${pages === 1 ? "page" : "pages"}` : "";
  return `${lead}${count} · ${size}`;
}

/**
 * A stored file as a card: the labeled tile at once, and a still of its
 * picture or first screen once the card is within a screen of the viewport.
 * A file that isn't here yet keeps its tile. One action opens the shared viewer.
 */
export function AttachmentCard({
  file,
  label,
  keptVersionLabel,
  storage,
  storageKnown = true,
  storageCurrent = true,
  showTextExcerpt = false,
  onOpen,
  action,
  width,
}: {
  file: Attachment;
  /** An authored label that differs from the file's name: it names the card. */
  label?: string | undefined;
  keptVersionLabel?: string | undefined;
  storage?: Availability | undefined;
  /**
   * False until the first availability read answers: nothing is asked of the file
   * before it, no still and no missing check, so a copy that is only still in the
   * storage is not taken for a lost or undrawable one.
   */
  storageKnown?: boolean;
  storageCurrent?: boolean;
  showTextExcerpt?: boolean;
  onOpen: MouseEventHandler<HTMLButtonElement>;
  action?: ReactNode;
  width?: number | undefined;
}) {
  const visible = useVisible();
  // A report's still is a live page of several MB: it goes when the card is far away.
  const [ref, near] = useNearViewport<HTMLDivElement>(
    stillKind(file) === "html" && "screen",
  );
  const here =
    storageKnown && (storage === undefined || storage.state === "downloaded");
  const still = useStill(
    file,
    near && here,
    showTextExcerpt ? "all-with-text" : "all",
    storageCurrent,
  );
  const missing = useMissing(file, here, near && storageCurrent);
  const drive = useDriveType(file, near);
  const [broken, setBroken] = useState<string | null>(null);
  const named = label && label !== file.display_name ? label : undefined;
  const caption = cardCaption(
    file,
    storage,
    still?.kind === "pdf" ? still.pages : undefined,
    missing,
    drive,
  );
  return (
    <FileCard
      ref={ref}
      name={named ?? file.display_name}
      tooltip={named ? file.display_name : undefined}
      caption={
        keptVersionLabel ? (
          <>
            <DesktopIcon
              name="Bookmark"
              size={12}
              className="me-1 inline align-text-top"
            />
            <span className="sr-only">Kept version </span>
            {keptVersionLabel}
            {(missing || stateWord(file) || still?.kind === "text") && (
              <>
                <span aria-hidden="true"> · </span>
                {caption}
              </>
            )}
          </>
        ) : (
          caption
        )
      }
      glyph={
        <FileIcon
          family={drive?.family ?? fileType(file.original_filename).family}
        />
      }
      label={tileLabel(file, drive)}
      still={
        still?.kind === "image" ? (
          <img
            key={still.url}
            className="file-card-still"
            src={still.url}
            hidden={!still.loaded}
            alt=""
            onLoad={still.onLoad}
            onError={still.onError}
          />
        ) : still?.kind === "pdf" && broken !== still.url ? (
          <img
            className="file-card-still"
            data-paper=""
            src={still.url}
            alt=""
            onError={() => setBroken(still.url)}
          />
        ) : still?.kind === "html" && visible ? (
          <ReportCardStill srcdoc={still.srcdoc} />
        ) : still?.kind === "text" ? (
          <FileCardExcerpt text={still.text} />
        ) : undefined
      }
      onOpen={onOpen}
      action={action}
      width={width}
    />
  );
}
