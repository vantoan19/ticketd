import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { lazyView } from "@/app/lazy-view";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { Progress } from "@/components/ui/progress";
import { useStatusLine } from "@/components/ui/use-status-line";
import { storageName } from "@/features/sync/storage-name";
import { useSyncStatus } from "@/features/sync/sync-status";
import {
  attachments,
  type HtmlPreviewArchiveFallback,
} from "@/lib/api/attachments";
import { syncApi } from "@/lib/sync-api";
import { useVisible } from "@/lib/workspace-reads";
import { DriveAccessRecovery } from "./DriveAccessRecovery";
import {
  HtmlStage,
  type HtmlPlacing,
  type HtmlStageCommands,
} from "./HtmlStage";
import { ImageStage } from "./ImageStage";
import {
  PdfStage,
  type CapturePdfPosition,
  type PdfPlacing,
  type PdfReadingPosition,
  type StageKeys,
} from "./PdfStage";
import { PreviewLoading, PreviewState, RetryActions } from "./PreviewState";
import { drawnFromSvg } from "./preview-places";
import { SvgStage } from "./SvgStage";
import { TextStage } from "./TextStage";
import { UnsupportedPreview } from "./UnsupportedPreview";
import { extensionLabel, fileType } from "./file-words";
import { formatProgress, formatSize } from "./format-size";
import { openBlocked, restoreQuarantinedFile } from "./preview-actions";
import type { Preview } from "./use-attachment-preview";
import type { MediaPlacing } from "@/features/discussions/media-player";
import type { OnSelectionComment } from "@/features/chats/SelectionComments";
import { WordsReview, type WordSelection } from "./WordsReview";

const ManagedFileView = lazyView(() =>
  import("@/features/chats/ChatFileStage").then(
    (module) => module.ManagedFileView,
  ),
);

/** The largest file the app previews at all (100 MiB); a picture under it that is too large has too many pixels. */
const PREVIEW_BYTES = 100 * 1024 * 1024;

export function Media({
  name,
  mime,
  url,
  onError,
  placing,
  active = true,
  crossOrigin,
}: {
  placing?: MediaPlacing | undefined;
  name: string;
  mime: string;
  url: string;
  onError: () => void;
  active?: boolean;
  crossOrigin?: "anonymous";
}) {
  const media = useRef<HTMLMediaElement>(null);
  const onPlayer = placing?.onPlayer;
  const [player, setPlayer] = useState<HTMLMediaElement | null>(null);
  const attach = useCallback(
    (node: HTMLMediaElement | null) => {
      media.current = node;
      setPlayer(node);
      onPlayer?.(node);
    },
    [onPlayer],
  );
  const visible = useVisible();
  // A film's size comes with its first data; until then the browser draws a small box.
  const [sized, setSized] = useState(false);
  useEffect(() => {
    if (!visible || !active) media.current?.pause();
  }, [visible, active]);
  useEffect(() => {
    const element = media.current;
    // Strict Mode rehearses cleanup/setup; restore the source it removed. Setting a
    // source that is already there would load the file again.
    if (element && element.getAttribute("src") !== url)
      element.setAttribute("src", url);
    return () => {
      if (!element) return;
      element.pause();
      element.removeAttribute("src");
      element.load();
    };
  }, [url]);
  const props = {
    src: url,
    crossOrigin,
    controls: !placing?.frame,
    preload: "metadata",
    onError,
    "aria-label": name,
  } as const;
  const audio = mime.startsWith("audio/");
  const element = audio ? (
    <audio {...props} ref={attach} />
  ) : (
    <video
      {...props}
      ref={attach}
      data-unsized={sized ? undefined : ""}
      onLoadedMetadata={() => setSized(true)}
    />
  );
  return placing?.frame ? placing.frame(element, player, audio) : element;
}

/** The recessed stage: the file itself, or one plain sentence about why not. */
export function PreviewStage({
  preview,
  onReplace,
  onRestoreBackup,
  onChanged,
  onNavigate,
  renaming,
  stageRef,
  stageTabIndex,
  place,
  fading = false,
  capturePdfPosition,
  pdfReadingPosition,
  onHtmlEscape,
  htmlStageCommands,
  dismissTextFind,
  htmlPreviewActive = true,
  imageControls,
  narrowPicture = false,
  pictureOverlay,
  selectionReview,
  pdfPlacing,
  htmlPlacing,
  htmlInset,
  mediaPlacing,
}: {
  preview: Preview;
  /** The viewer's stage takes focus when it opens, so the reading keys work at once. */
  stageRef?: RefObject<HTMLDivElement | null>;
  stageTabIndex?: number;
  /** "2 of 6", when the viewer steps through files. */
  place?: string | undefined;
  /** A file reached by Previous or Next fades in; the first one does not. */
  fading?: boolean;
  capturePdfPosition?: CapturePdfPosition;
  pdfReadingPosition?: PdfReadingPosition | undefined;
  onReplace: (() => void) | undefined;
  onRestoreBackup: (() => void) | undefined;
  onChanged: (() => void) | undefined;
  onNavigate?: (() => void) | undefined;
  onHtmlEscape?: (() => void) | undefined;
  htmlStageCommands?: React.Ref<HtmlStageCommands> | undefined;
  dismissTextFind?: React.Ref<() => boolean> | undefined;
  /** Only the selected Chat tab owns a live HTML preview session. */
  htmlPreviewActive?: boolean;
  imageControls?: ReactNode;
  /** Pins drawn over a picture. */
  pictureOverlay?: ReactNode;
  selectionReview?:
    | {
        locator: string;
        onComment: OnSelectionComment;
        onWordComment: (page: number | null, words: WordSelection) => void;
        readHtmlWords: () => Promise<string>;
      }
    | undefined;
  /** A discussion's places on PDF pages and in HTML reports. */
  pdfPlacing?: PdfPlacing | undefined;
  htmlPlacing?: HtmlPlacing | undefined;
  /** The room around an HTML report's page, where a viewer wants other than the usual. */
  htmlInset?: number | undefined;
  mediaPlacing?: MediaPlacing | undefined;
  narrowPicture?: boolean;
  renaming: boolean;
}) {
  const { file, info: facts, busy, error, external, awaited, failed } = preview;
  const previewKey = `${preview.workspace}/${file?.id}/${file?.locator}/${preview.attempt}`;
  const [listingKey, setListingKey] = useState<string>();
  const [archiveFallback, setArchiveFallback] = useState<{
    previewKey: string;
    result: HtmlPreviewArchiveFallback;
  }>();
  if (archiveFallback && archiveFallback.previewKey !== previewKey)
    setArchiveFallback(undefined);
  const info =
    facts?.html_bundle_pending && archiveFallback?.previewKey === previewKey
      ? {
          ...facts,
          status: archiveFallback.result.archive_status,
          message: archiveFallback.result.message,
          html_bundle_pending: false,
        }
      : facts;
  const reportArchive =
    file &&
    /\.zip$/i.test(file.original_filename) &&
    (info?.html_bundle || info?.html_bundle_pending);
  const showListing = listingKey === previewKey;
  const drawable = info ? info.status === "available" && info : preview.known;
  const { apply, status: syncStatus } = useSyncStatus();
  const scroller = useRef<HTMLDivElement | null>(null);
  const stageKeys: StageKeys = useRef(null);
  // The stage is also the scroller the formats lay themselves out in.
  const stage = useCallback(
    (element: HTMLDivElement | null) => {
      scroller.current = element;
      if (stageRef) stageRef.current = element;
    },
    [stageRef],
  );
  function retryPreview() {
    // Retry replaces the failed canvas. Leave keyboard focus in the file.
    scroller.current?.focus({ preventScroll: true });
    preview.retry();
  }
  const type = fileType(file?.original_filename ?? "", info?.media_type);
  const provider = syncStatus?.provider;
  const storage = storageName(provider);
  const label = extensionLabel(file?.original_filename ?? "");
  const noPreview = (reason: string) =>
    file && (
      <UnsupportedPreview
        preview={preview}
        file={file}
        family={type.family}
        label={label}
        reason={reason}
        renaming={renaming}
        onNavigate={onNavigate}
      />
    );
  const statusLine = useStatusLine();
  const notice = file?.quarantined && !preview.gone && (
    <Alert size="compact" data-quarantine="">
      <DesktopIcon name="Info" size="inherit" />
      <AlertDescription>
        Quarantined. Restore it to use it in new places.
      </AlertDescription>
      <Button
        size="compact"
        disabled={busy}
        onClick={() =>
          void preview.action("restore the file", async () => {
            statusLine.show(
              await restoreQuarantinedFile(file, () => {
                preview.retryIfShown(file.id);
                onChanged?.();
              }),
            );
          })
        }
      >
        Restore file
      </Button>
    </Alert>
  );
  let body: ReactNode;
  let reportShown = false;
  let pdfShown = false;
  let pictureShown = false;
  let textShown = false;
  if (external && file)
    body = (
      <DriveAccessRecovery
        key={`${preview.workspace}/${file.id}`}
        id={file.id}
        onRefresh={preview.refreshDrive}
        uploadedCopy={preview.uploadedCopy}
        copy={preview.copy}
        family={type.family}
        label={`${label === "FILE" ? "DRIVE" : label} ↗`}
        renderContent={(name, revision) => (
          <ManagedFileView
            key={`${previewKey}/${revision}`}
            workspace={preview.workspace}
            id={file.id}
            title={name}
            drive
          />
        )}
      />
    );
  else if (file?.purge_state === "purged")
    body = (
      <PreviewState
        family={type.family}
        label={label}
        title="Deleted permanently"
        sentence="Its name stays in ticketd. The file itself can only come back from an older backup."
        action={
          onRestoreBackup && (
            <Button variant="outline" size="sm" onClick={onRestoreBackup}>
              Restore from a backup…
            </Button>
          )
        }
      />
    );
  else if (file?.purge_state === "pending")
    body = (
      <PreviewState
        family={type.family}
        label={label}
        title="Deleting permanently"
        sentence="ticketd started deleting its stored copy. Finish deleting it from Files."
      />
    );
  else if (preview.missing)
    body = (
      <PreviewState
        family={type.family}
        label={label}
        attention
        title={
          info?.status === "incomplete"
            ? "Incomplete on this computer"
            : "Missing from this computer"
        }
        sentence="It may have been moved or deleted outside ticketd. Its name and the places that use it are kept."
        action={
          <>
            {onReplace && (
              <Button variant="outline" size="sm" onClick={onReplace}>
                Replace file…
              </Button>
            )}
            {onRestoreBackup && (
              <Button variant="ghost" size="sm" onClick={onRestoreBackup}>
                Restore from a backup…
              </Button>
            )}
          </>
        }
      />
    );
  else if (awaited && file) {
    const downloading = preview.stored?.state === "downloading";
    const size = file.size_bytes;
    const percent = preview.stored?.progress ?? null;
    const download = () => preview.downloadManually();
    const failure = preview.stored?.failure ?? null;
    const where = provider === "s3" ? storage.place : storage.full;
    if (preview.signedOut && !downloading)
      body = (
        <PreviewState
          family={type.family}
          label={label}
          role="status"
          attention
          title="Needs sign-in"
          sentence={`Sign in to ${provider === "s3" ? "AWS" : "Google"} to download this file.`}
          action={
            <Button
              size="sm"
              disabled={busy}
              onClick={() =>
                void preview.action("sign in", async () => {
                  apply(await syncApi.recover());
                })
              }
            >
              Sign in
            </Button>
          }
          extra={error && <FailureAlert size="compact" failure={error} />}
        />
      );
    else if (error && !downloading)
      body = (
        <PreviewState
          family={type.family}
          label={label}
          role="alert"
          title={error.title}
          sentence={error.sentence}
          action={<RetryActions onRetry={download} details={error.details} />}
        />
      );
    else if (failure !== null && !downloading)
      body = (
        <PreviewState
          family={type.family}
          label={label}
          role="alert"
          title="Couldn’t download"
          sentence={`${storage.full} didn’t answer. Nothing changed on this computer.`}
          action={
            <RetryActions
              onRetry={download}
              details={failure}
              disabled={busy}
            />
          }
        />
      );
    else
      body = (
        <PreviewState
          family={type.family}
          label={label}
          role="status"
          title={downloading ? "Downloading…" : "Not downloaded"}
          sentence={
            downloading
              ? size !== null && percent !== null
                ? formatProgress((size * Math.min(percent, 100)) / 100, size)
                : ""
              : `It’s in ${where}. Download it to preview it here.`
          }
          action={
            downloading ? (
              size !== null && percent !== null ? (
                <span className="attachment-state-progress">
                  <Progress value={percent} aria-label="Download progress" />
                </span>
              ) : null
            ) : preview.stored?.state === "not_downloaded" ? (
              <Button size="sm" disabled={busy} onClick={download}>
                <DesktopIcon name="CloudDownload" />
                Download{size !== null && ` · ${formatSize(size)}`}
              </Button>
            ) : null
          }
        />
      );
  } else if (preview.availabilityFailure && !preview.availabilityKnown)
    body = (
      <FailureState
        failure={preview.availabilityFailure}
        onRetry={preview.availability.retry}
      />
    );
  else if (!preview.availabilityKnown)
    body = <PreviewLoading shape={type.family === "pdf" ? "page" : "block"} />;
  else if (preview.availabilityOmitted)
    body = (
      <PreviewState
        family={type.family}
        label={label}
        title="File unavailable"
        sentence="This Workspace did not list the file."
        action={
          <RetryActions
            onRetry={() => {
              void preview.availability.retry();
              preview.retry();
            }}
          />
        }
      />
    );
  else if (failed && file)
    body = (
      <PreviewState
        family={type.family}
        label={label}
        role="alert"
        title={`Couldn’t show this ${type.word.toLowerCase()}`}
        sentence={
          !renaming && !busy && openBlocked(preview) === null
            ? "ticketd may not play how it was saved. Open it in its app, or retry."
            : "ticketd may not play how it was saved."
        }
        action={<RetryActions onRetry={preview.retry} />}
      />
    );
  else if (drawable && file && drawable.media_type) {
    const mediaKey = `${preview.workspace}/${file.id}/${preview.attempt}`;
    const mediaUrl = attachments.mediaUrl(
      preview.workspace,
      file.id,
      file.locator,
    );
    if (drawable.media_type.startsWith("image/")) {
      pictureShown = true;
      body = (
        <ImageStage
          key={mediaKey}
          file={file}
          url={mediaUrl}
          size={drawable.picture}
          onError={preview.mediaFailed}
          onNaturalSize={preview.setPictureSize}
          controls={imageControls}
          narrow={narrowPicture}
          overlay={pictureOverlay}
          scrollerRef={scroller}
          keysRef={stageKeys}
        />
      );
    } else
      body = (
        <Media
          key={mediaKey}
          name={file.display_name}
          mime={drawable.media_type}
          url={mediaUrl}
          onError={preview.mediaFailed}
          placing={mediaPlacing}
        />
      );
  } else if (info?.status === "unavailable")
    body = (
      <PreviewState
        family={type.family}
        label={label}
        role="alert"
        title="Couldn’t read this file"
        sentence="Check that the stored copy is accessible on this computer, then try again."
        action={
          <RetryActions onRetry={retryPreview} details={info.message ?? ""} />
        }
      />
    );
  else if (
    file &&
    info &&
    (info.status === "unsupported" || info.status === "available") &&
    ((reportArchive && showListing) ||
      /\.(?:md|markdown|csv|tsv|xlsx|xlsm|pptx|pptm|docx?|heic|heif)$/i.test(
        file.original_filename,
      ) ||
      (info.status === "unsupported" &&
        archiveFallback?.previewKey === previewKey))
  ) {
    body = (
      <ManagedFileView
        key={previewKey}
        workspace={preview.workspace}
        id={file.id}
        title={file.original_filename}
        expectedLocator={selectionReview?.locator}
        onSelectionComment={selectionReview?.onComment}
      />
    );
  } else if (info?.status === "invalid_html")
    body = noPreview(info.message ?? "This HTML report couldn’t be previewed.");
  else if (info?.status === "invalid_archive")
    body = noPreview(info.message ?? "This ZIP archive couldn’t be previewed.");
  else if (info?.status === "unsupported" && file?.size_bytes === 0)
    body = noPreview("This file is empty.");
  else if (info?.pdf && file) {
    pdfShown = true;
    body = (
      <PdfStage
        workspace={preview.workspace}
        file={file}
        attempt={preview.attempt}
        onRetry={preview.retry}
        scrollerRef={scroller}
        keysRef={stageKeys}
        capturePosition={capturePdfPosition}
        readingPosition={pdfReadingPosition}
        placing={pdfPlacing}
        expectedLocator={selectionReview?.locator}
        onWordComment={selectionReview?.onWordComment}
      />
    );
  } else if (
    (info?.html || info?.html_bundle || info?.html_bundle_pending) &&
    file
  ) {
    reportShown = htmlPreviewActive;
    body = htmlPreviewActive && (
      <>
        {info.html && selectionReview && (
          <WordsReview
            key={selectionReview.locator}
            label={`Words in ${file.display_name}`}
            read={selectionReview.readHtmlWords}
            onComment={(words) => selectionReview.onWordComment(null, words)}
          />
        )}
        <HtmlStage
          workspace={preview.workspace}
          file={file}
          attempt={preview.attempt}
          onRetry={preview.retry}
          onEscape={onHtmlEscape}
          onBundlePages={preview.recordBundle}
          onArchiveFallback={(result) =>
            setArchiveFallback({ previewKey, result })
          }
          commands={htmlStageCommands}
          placing={htmlPlacing}
          inset={htmlInset}
        />
      </>
    );
  } else if (file && drawnFromSvg(preview)) {
    // An SVG is a picture, drawn as an image (never as a document).
    pictureShown = true;
    body = (
      <SvgStage
        key={`${preview.workspace}/${file.id}/${file.locator}/${preview.attempt}`}
        workspace={preview.workspace}
        file={file}
        attempt={preview.attempt}
        onRetry={preview.retry}
        onError={preview.mediaFailed}
        overlay={pictureOverlay}
        controls={imageControls}
        onNaturalSize={preview.setPictureSize}
        scrollerRef={scroller}
        keysRef={stageKeys}
      />
    );
  } else if (info?.text && file) {
    textShown = true;
    body = (
      <TextStage
        workspace={preview.workspace}
        file={file}
        dismissFind={dismissTextFind}
        scope={info.text}
        attempt={preview.attempt}
        onRetry={retryPreview}
        scrollerRef={scroller}
        keysRef={stageKeys}
        reachable={!stageRef}
      />
    );
  } else if (info?.status === "too_large") {
    // A picture within the file-size limit is held back by its pixels, not its bytes.
    const size = file?.size_bytes;
    const tooManyPixels =
      type.family === "image" && size != null && size <= PREVIEW_BYTES;
    const sizeNote = size == null ? "" : ` (${formatSize(size)})`;
    body = noPreview(
      tooManyPixels
        ? "Its picture has too many pixels to show here."
        : label === "ZIP" && info.message
          ? info.message
          : `This file is too large to preview${sizeNote}.`,
    );
  } else if (info?.text_excerpt)
    body = (
      <div className="attachment-preview-textual">
        <pre
          className="attachment-preview-text"
          aria-label={`Text of ${file?.display_name ?? "the file"}`}
          tabIndex={0}
        >
          {info.text_excerpt.text}
        </pre>
        {info.text_excerpt.truncated && (
          <p className="attachment-preview-text-note">
            Showing the start of the file. Open it to read the rest.
          </p>
        )}
      </div>
    );
  else if (info)
    body = noPreview(
      type.family === "archive"
        ? `ticketd can't show what's inside a ${type.word}.`
        : "ticketd can't preview this file.",
    );
  else if (error)
    body = <FailureState failure={error} onRetry={retryPreview} />;
  else
    body = <PreviewLoading shape={type.family === "pdf" ? "page" : "block"} />;
  return (
    <div
      ref={stage}
      className="attachment-preview-stage"
      // The format showing in the stage (a PDF's or picture's zoom keys) hears the keys first.
      onKeyDown={(event) => stageKeys.current?.(event)}
      tabIndex={stageRef ? (stageTabIndex ?? (textShown ? 0 : -1)) : -1}
      {...(stageRef && {
        role: "group",
        "aria-label": [file?.display_name ?? "File", type.word, place]
          .filter(Boolean)
          .join(", "),
      })}
      data-report={reportShown ? "" : undefined}
      data-pdf={pdfShown ? "" : undefined}
      data-picture={pictureShown ? "" : undefined}
      data-text={textShown ? "" : undefined}
    >
      {notice}
      {preview.refreshFailure && (
        <FailureAlert
          size="compact"
          failure={preview.refreshFailure.failure}
          onRetry={preview.refreshFailure.retry}
        />
      )}
      {preview.availabilityKnown && preview.availabilityFailure && (
        <FailureAlert
          size="compact"
          failure={preview.availabilityFailure}
          onRetry={preview.availability.retry}
        />
      )}
      {reportArchive && (
        <div className="flex justify-end p-2">
          <Button
            size="compact"
            variant="ghost"
            onClick={() => setListingKey(showListing ? undefined : previewKey)}
          >
            {showListing ? "View report" : "View archive"}
          </Button>
        </div>
      )}
      <div
        // Another file is another canvas: it fades in rather than swapping.
        key={place ? (file?.id ?? "") : undefined}
        className="attachment-preview-canvas"
        data-fading={fading ? "" : undefined}
      >
        {body}
      </div>
    </div>
  );
}
