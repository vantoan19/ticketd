import {
  useSaveAsArtifact,
  useSaveChatFile,
} from "@/features/artifacts/save-as-artifact";
import { invoke } from "@tauri-apps/api/core";
import { z } from "zod";
import type { ChatArtifactFile } from "@/lib/api/artifacts";
import { Sheets } from "@/features/artifacts/sheet/Sheets";
import { Slides } from "@/features/artifacts/slides/Slides";
import {
  useCallback,
  useContext,
  memo,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEventHandler,
  type ReactNode,
  type Ref,
} from "react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Input } from "@/components/ui/input";
import {
  clickedPreview,
  CurrentFileOpener,
  turnChangesTarget,
  type WorkingFile,
} from "./chat-file-tabs";
import { useWorkingFileHistory } from "./working-file-history";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { EmptyState } from "@/components/ui/empty-state";
import { draftOf } from "./drafts";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { ArrowUpRight, ChevronDown, File, Package } from "@/lib/icons";
import { withoutVerbatim } from "@/lib/paths";
import type { HtmlStageCommands } from "@/features/attachments/HtmlStage";
import { openHtmlFindShortcut } from "@/features/attachments/html-preview-keys";
import { ImageStage } from "@/features/attachments/ImageStage";
import type { Size } from "@/features/attachments/image-layout";
import { PdfStage, type StageKeys } from "@/features/attachments/PdfStage";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { useHistoricalPreview } from "@/features/attachments/use-historical-preview";
import { Media, PreviewStage } from "@/features/attachments/PreviewStage";
import { StaticHtmlStage } from "@/features/attachments/StaticHtmlStage";
import { WordPage } from "@/features/attachments/WordPage";
import {
  WordsReview,
  type WordSelection,
} from "@/features/attachments/WordsReview";
import { reportWords } from "@/features/attachments/html-report";
import { SvgStage } from "@/features/attachments/SvgStage";
import {
  TextStage,
  type TextLineActions,
} from "@/features/attachments/TextStage";
import { useLineCommentRows } from "./line-comment-rows";
import {
  useSelectionComments,
  type OnSelectionComment,
} from "./SelectionComments";
import { usePictureComments, type PictureReview } from "./PictureComments";
import {
  picturePreviewUrl,
  readManagedPicture,
} from "./picture-comment-anchors";
import { formatSize } from "@/features/attachments/format-size";
import { ViewBar, ViewBarGroup } from "@/features/attachments/ViewBar";
import {
  openBlocked,
  previewFileLabel,
  storedBlocked,
  exportFile,
} from "@/features/attachments/preview-actions";
import { usePreview } from "@/features/attachments/use-attachment-preview";
import { attachments } from "@/lib/api/attachments";
import { invoke as invokeBridge } from "@/lib/api/bridge-failure";
import { githubPullRequestLink } from "@/lib/api/github-pull-requests";
import { workspaceClient } from "@/lib/api/workspace";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { BackgroundTaskStage } from "./BackgroundTaskStage";
import { useChatGitCommitVersion } from "./chat-git";
import { InlineDiffView } from "./InlineDiffView";
import { languageOf } from "@/features/markdown/code-language";
import { ChangeCounts, TurnChangesStage } from "./TurnChangesStage";
import { ExternalLink } from "@/features/markdown/MarkdownDocument";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { OutputBox } from "./OutputBox";
import {
  pickedFileTab,
  type MainObjectOwner,
  type OwnerTab,
  type TabTarget,
} from "@/features/tabs/owner-tabs";
import {
  ChatError,
  chatImageSource,
  useChatClient,
  type ChatAttachmentPreview,
  type ChatClient,
  localFilePreviewSchema,
  turnChangesSchema,
  type LocalFilePreview,
  type TranscriptItem,
} from "./client";
import "@/features/attachments/attachment-preview.css";

type Result<T> =
  | { value: T }
  | { failure: FailureDescription; missing: boolean; replaced?: boolean };

export type QuickLookReadingPosition = {
  capture: () => Promise<void> | void;
  restore?: () => void;
};

/** Read the selected file only, and never apply a result after its tab leaves. */
function useStageRead<T>(
  read: () => Promise<T>,
  action: string,
  live = false,
  release?: (value: T) => void,
) {
  const [result, setResult] = useState<Result<T>>();
  const [attempt, setAttempt] = useState(0);
  const [refreshFailed, setRefreshFailed] = useState(false);
  useEffect(() => {
    let shown = true;
    let dispose: (() => void) | undefined;
    let refresh: ReturnType<typeof setTimeout> | undefined;
    const load = (refreshing = false) =>
      read()
        .then(
          (value) => {
            if (release) {
              if (!shown) {
                release(value);
                return;
              }
              dispose = () => release(value);
            }
            if (shown) {
              setResult({ value });
              setRefreshFailed(false);
            }
          },
          (error: unknown) => {
            if (!shown) return;
            if (refreshing) {
              setRefreshFailed(true);
            } else {
              setResult({
                failure: describeFailure(error, action),
                missing: error instanceof ChatError && error.code === "gone",
              });
            }
          },
        )
        .finally(() => {
          if (shown && live) refresh = setTimeout(() => void load(true), 1500);
        });
    void load();
    return () => {
      shown = false;
      clearTimeout(refresh);
      dispose?.();
    };
  }, [read, action, attempt, live, release]);
  return {
    result,
    setResult,
    attempt,
    refreshFailed,
    retry: () => {
      setResult(undefined);
      setAttempt((a) => a + 1);
    },
  };
}

function FileUnavailable({ children }: { children: ReactNode }) {
  return <div className="p-4 text-muted-foreground">{children}</div>;
}

function splitFilePath(raw: string): { dir: string; base: string } {
  const normalized = withoutVerbatim(raw);
  const slash = Math.max(
    normalized.lastIndexOf("/"),
    normalized.lastIndexOf("\\"),
  );
  if (slash < 0) return { dir: "", base: normalized };
  return {
    dir: normalized.slice(0, slash + 1),
    base: normalized.slice(slash + 1),
  };
}

function FilePathLabel({ path }: { path: string }) {
  const full = withoutVerbatim(path);
  const { dir, base } = splitFilePath(full);
  return (
    <Tooltip content={full}>
      <bdo className="file-stage-path" dir="ltr" tabIndex={0}>
        {dir && <span className="file-stage-path-dir">{dir}</span>}
        <span className="file-stage-path-base">{base || full}</span>
      </bdo>
    </Tooltip>
  );
}

function InsetStage({
  children,
  path,
  metadata,
  action,
  header,
  onKeyDown,
  onSurface = false,
}: {
  children: ReactNode;
  path?: string | undefined;
  metadata?: string | undefined;
  action?: ReactNode;
  header?: ReactNode;
  onKeyDown?: KeyboardEventHandler<HTMLDivElement>;
  onSurface?: boolean;
}) {
  return (
    <div
      className="chat-file-stage flex min-h-0 min-w-0 flex-1 flex-col bg-(--recessed) data-[surface]:bg-(--surface)"
      data-surface={onSurface || undefined}
      onKeyDown={onKeyDown}
    >
      {header ??
        ((path || action) && (
          <div className="file-stage-toolbar" data-file-header="">
            {path && (
              <div className="file-stage-identity">
                <FilePathLabel path={path} />
                {metadata && (
                  <span className="file-stage-meta">{metadata}</span>
                )}
              </div>
            )}
            {action && <div className="file-stage-actions">{action}</div>}
          </div>
        ))}
      {children}
    </div>
  );
}

function FileActionsMenu({ children }: { children: ReactNode }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton label="File actions" size="icon-compact">
          <DesktopIcon name="Ellipsis" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">{children}</DropdownMenuContent>
    </DropdownMenu>
  );
}

type ActionState = { busy: boolean; failure?: FailureDescription };
const ACTION_IDLE: ActionState = { busy: false };

const actionStores = new WeakMap<
  ChatClient,
  {
    states: Map<string, ActionState>;
    listeners: Set<() => void>;
  }
>();

function actionStore(client: ChatClient) {
  let store = actionStores.get(client);
  if (!store) {
    store = { states: new Map(), listeners: new Set() };
    actionStores.set(client, store);
  }
  return store;
}

function setActionState(client: ChatClient, key: string, state: ActionState) {
  const store = actionStore(client);
  if (!state.busy && !state.failure) {
    store.states.delete(key);
  } else {
    store.states.set(key, state);
  }
  for (const listener of store.listeners) listener();
}

function FileAction({
  actionKey,
  label,
  icon,
  verb,
  onClick,
}: {
  actionKey: string;
  label: string;
  icon?: ReactNode;
  verb: string;
  onClick: () => Promise<void>;
}) {
  const client = useChatClient();
  const store = actionStore(client);
  const { busy, failure } = useSyncExternalStore(
    useCallback(
      (listener) => {
        store.listeners.add(listener);
        return () => store.listeners.delete(listener);
      },
      [store],
    ),
    () => store.states.get(actionKey) ?? ACTION_IDLE,
  );
  const run = () => {
    setActionState(client, actionKey, { busy: true });
    void onClick().then(
      () => setActionState(client, actionKey, { busy: false }),
      (error: unknown) =>
        setActionState(client, actionKey, {
          busy: false,
          failure: describeFailure(error, verb),
        }),
    );
  };
  return (
    <div className="min-w-0">
      {icon ? (
        <IconButton
          label={label}
          size="icon-compact"
          disabled={busy}
          onClick={run}
        >
          {icon}
        </IconButton>
      ) : (
        <Button
          type="button"
          variant="ghost"
          size="compact"
          disabled={busy}
          onClick={run}
        >
          {label}
        </Button>
      )}
      {failure && <FailureState size="inline" failure={failure} />}
    </div>
  );
}

function WorkspaceStage({
  tab,
  active,
  readingPosition,
  chatId,
  onShowDraft,
}: {
  tab: Extract<OwnerTab, { kind: "attachment" }>;
  active: boolean;
  readingPosition?: Ref<QuickLookReadingPosition> | undefined;
  chatId?: string | undefined;
  onShowDraft?: (() => void) | undefined;
}) {
  const current = usePreview(tab.target, undefined, active);
  const preview = useHistoricalPreview(current, current.pinned, active);
  const { file, busy } = preview;
  const saveFile = useSaveAsArtifact();
  const saveArtifact = file && saveFile(file);
  const revision = current.pinned;
  const workspace = preview.workspace;
  const fileId = file?.id;
  const locator = file?.locator;
  const selectionSource =
    workspace && file?.kind === "local_snapshot" && !revision
      ? {
          kind: "managed" as const,
          workspace,
          id: file.id,
          name: file.display_name,
          revision: file.locator,
        }
      : undefined;
  const { select, form } = useSelectionComments(
    chatId,
    selectionSource,
    onShowDraft,
  );
  const pictureAvailable =
    preview.info?.status === "available" &&
    (preview.info.media_type?.startsWith("image/") ||
      /\.svg$/i.test(file?.original_filename ?? ""));
  const [managedPicture, setManagedPicture] = useState<{
    key: string;
    url: string;
  }>();
  const managedKey = JSON.stringify([workspace, fileId, locator]);
  useEffect(() => {
    if (
      !active ||
      !chatId ||
      !pictureAvailable ||
      !fileId ||
      !locator ||
      !workspace
    )
      return;
    let current = true;
    void readManagedPicture({
      kind: "managed",
      workspace,
      id: fileId,
      locator,
    }).then(
      (url) => {
        if (current && url) setManagedPicture({ key: managedKey, url });
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [
    active,
    chatId,
    pictureAvailable,
    workspace,
    fileId,
    locator,
    managedKey,
  ]);
  const pictureComments = usePictureComments(
    chatId && file
      ? {
          chatId,
          title: file.display_name,
          onShowDraft,
          source: {
            kind: "managed",
            workspace,
            id: file.id,
            locator: file.locator,
          },
        }
      : undefined,
    pictureAvailable && managedPicture?.key === managedKey
      ? managedPicture.url
      : undefined,
  );
  const stage = useRef<HTMLDivElement>(null);
  const htmlCommands = useRef<HtmlStageCommands>(null);
  const dismissTextFind = useRef<() => boolean>(null);
  useImperativeHandle(
    readingPosition,
    () => ({
      capture: () => htmlCommands.current?.captureReadingPosition(),
      restore: () => htmlCommands.current?.restoreReadingPosition(),
    }),
    [],
  );
  useLayoutEffect(() => {
    if (!active) return;
    const inspector = stage.current?.closest(".chat-inspector");
    const dismissReaderLayer = (event: Event) => {
      if (htmlCommands.current?.handleEscape() || dismissTextFind.current?.())
        event.preventDefault();
    };
    inspector?.addEventListener("ticketd:inspector-escape", dismissReaderLayer);
    return () =>
      inspector?.removeEventListener(
        "ticketd:inspector-escape",
        dismissReaderLayer,
      );
  }, [active]);
  const displayPath = file ? previewFileLabel(file, tab.title) : undefined;
  const metadata = [
    file?.size_bytes != null && formatSize(file.size_bytes),
    preview.pictureSize &&
      `${preview.pictureSize.width} × ${preview.pictureSize.height}`,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <InsetStage
      onKeyDown={(event) => {
        if (event.defaultPrevented) return;
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          if (htmlCommands.current?.handleEscape()) event.preventDefault();
          return;
        }
        openHtmlFindShortcut(event, htmlCommands.current);
      }}
      path={displayPath}
      metadata={metadata}
      action={
        file && (
          <>
            {revision && preview.downloadVersion && preview.missing && (
              <Button
                type="button"
                variant="ghost"
                size="compact"
                disabled={busy}
                onClick={() => void preview.downloadVersion?.()}
              >
                Download version
              </Button>
            )}
            <FileActionsMenu>
              {saveArtifact && (
                <DropdownMenuItem
                  onSelect={() => window.setTimeout(saveArtifact, 0)}
                >
                  Save as Artifact…
                </DropdownMenuItem>
              )}
              <DropdownMenuItem
                disabled={busy || openBlocked(preview) !== null}
                onSelect={() =>
                  void preview.action("open the file", () =>
                    attachments.open(file.id),
                  )
                }
              >
                <ArrowUpRight aria-hidden />
                Open externally
              </DropdownMenuItem>
              <DropdownMenuItem
                disabled={busy || storedBlocked(preview) !== null}
                onSelect={() => exportFile(preview, file)}
              >
                Export…
              </DropdownMenuItem>
            </FileActionsMenu>
          </>
        )
      }
    >
      {preview.error && preview.info && !preview.awaited && (
        <FailureState failure={preview.error} />
      )}
      {pictureComments.editor}
      {form}
      <PreviewStage
        stageRef={stage}
        stageTabIndex={0}
        preview={preview}
        imageControls={pictureComments.control}
        pictureOverlay={pictureComments.overlay}
        selectionReview={
          select &&
          selectionSource && {
            locator: selectionSource.revision,
            onComment: select,
            onWordComment: (page, words) => commentOnWords(select, words, page),
            readHtmlWords: async () => {
              const { view } = await readManagedFileView(
                workspace,
                selectionSource.id,
                false,
                selectionSource.revision,
              );
              if (view.kind !== "html")
                throw new Error(
                  view.kind === "unreadable"
                    ? view.reason
                    : "This file is not an HTML report.",
                );
              return reportWords(view.text);
            },
          }
        }
        htmlStageCommands={htmlCommands}
        dismissTextFind={dismissTextFind}
        htmlPreviewActive={active}
        onHtmlEscape={() => {
          // A verified Escape from the focused frame follows the same Chat layers.
          stage.current?.dispatchEvent(
            new KeyboardEvent("keydown", {
              key: "Escape",
              bubbles: true,
              cancelable: true,
            }),
          );
        }}
        renaming={false}
        onReplace={undefined}
        onRestoreBackup={undefined}
        onChanged={undefined}
      />
    </InsetStage>
  );
}

function SnapshotStage({
  title,
  preview,
  attempt,
  retry,
  quickLook,
  readingPosition,
  lineJump,
  language,
  views,
  workingFile,
  editedLines,
  lineActions,
  onSelectionComment,
  showEarlier,
  newerLines,
  pictureReview,
  onImageSize,
}: {
  title: string;
  preview:
    | Exclude<ChatAttachmentPreview, { kind: "view" }>
    | Exclude<LocalFilePreview, { kind: "recording" }>;
  attempt: number;
  retry: () => void;
  quickLook?: boolean | undefined;
  readingPosition?: Ref<QuickLookReadingPosition> | undefined;
  lineJump?: { line: number; id: number | undefined } | undefined;
  language?: string | undefined;
  views?: ReactNode;
  workingFile?: boolean | undefined;
  editedLines?: ReadonlySet<number> | undefined;
  lineActions?: TextLineActions | undefined;
  onSelectionComment?: OnSelectionComment | undefined;
  showEarlier?: ReactNode;
  newerLines?: boolean | undefined;
  pictureReview?: PictureReview | undefined;
  onImageSize?: ((size: Size) => void) | undefined;
}) {
  const scrollerRef = useRef<HTMLDivElement>(null);
  const capturePaneSize = useRef<() => void>(null);
  const dismissFind = useRef<() => boolean>(null);
  useImperativeHandle(
    readingPosition,
    () => ({
      capture: () => capturePaneSize.current?.(),
    }),
    [],
  );
  useLayoutEffect(() => {
    if (!readingPosition) return;
    const inspector = scrollerRef.current?.closest(".chat-inspector");
    const dismissReaderLayer = (event: Event) => {
      if (dismissFind.current?.()) event.preventDefault();
    };
    inspector?.addEventListener("ticketd:inspector-escape", dismissReaderLayer);
    return () =>
      inspector?.removeEventListener(
        "ticketd:inspector-escape",
        dismissReaderLayer,
      );
  }, [readingPosition]);
  useLayoutEffect(() => {
    const scroller = scrollerRef.current;
    if (
      scroller?.closest("[data-chat-file-preview], [data-tab-stage-active]") ===
      document.activeElement
    )
      scroller?.focus({ preventScroll: true });
  }, []);
  const keysRef: StageKeys = useRef(null);
  const [broken, setBroken] = useState(false);
  const onError = () => setBroken(true);
  const file = { id: title, original_filename: title, display_name: title };
  const input = { file, attempt, onRetry: retry, scrollerRef, keysRef };
  const picture = preview.kind === "image" || preview.kind === "svg";
  const pictureComments = usePictureComments(
    pictureReview,
    !broken && picture ? picturePreviewUrl(preview) : undefined,
  );
  const unusable = (reason: string) => (
    <FileUnavailable>{reason}</FileUnavailable>
  );
  const body = () => {
    if (broken) return unusable("Couldn’t show this image.");
    switch (preview.kind) {
      case "image":
        return (
          <ImageStage
            {...input}
            url={preview.src}
            onError={onError}
            {...(onImageSize && { onNaturalSize: onImageSize })}
            controls={pictureComments.control}
            overlay={pictureComments.overlay}
          />
        );
      case "svg":
        return (
          <SvgStage
            {...input}
            content={preview.text}
            onError={onError}
            controls={pictureComments.control}
            overlay={pictureComments.overlay}
          />
        );
      case "pdf":
        return (
          <PdfStage
            {...input}
            content={preview.bytes}
            onWordComment={
              onSelectionComment &&
              ((page, words) => commentOnWords(onSelectionComment, words, page))
            }
          />
        );
      case "html":
        return (
          <StaticHtmlStage
            title={title}
            content={preview.text}
            renderUnusable={unusable}
            quickLook={quickLook}
            capturePaneSize={capturePaneSize}
            workingFile={workingFile}
          />
        );
      case "spreadsheet":
        return preview.content.kind === "workbook" &&
          preview.content.sheets.length ? (
          <Sheets
            name={title}
            sheets={preview.content.sheets}
            onComment={sheetComment(onSelectionComment)}
          />
        ) : (
          unusable(
            preview.content.kind === "unreadable"
              ? preview.content.reason
              : "This workbook has no visible sheets.",
          )
        );
      case "presentation":
        return preview.content.kind === "deck" ? (
          <Slides name={title} deck={preview.content.deck} />
        ) : (
          unusable(preview.content.reason)
        );
      case "word":
        return (
          <WordPage
            title={title}
            page={preview.page}
            onWordComment={wordsComment(onSelectionComment)}
          />
        );
      case "archive":
        return unusable("Open the ZIP to view its entries.");
      case "unreadable":
        return unusable(preview.reason);
      case "csv":
      case "log":
      case "text": {
        const size =
          preview.kind === "log"
            ? preview.total_bytes
            : new TextEncoder().encode(preview.text).byteLength;
        const start = preview.kind === "log" ? preview.start : 0;
        return (
          <TextStage
            {...input}
            content={preview.text}
            scope={{
              total_bytes: size,
              shown_bytes: size - start,
              partial: start > 0,
              ...(preview.kind === "log" && { logStart: start }),
            }}
            reachable={false}
            dismissFind={dismissFind}
            lineJump={lineJump}
            language={language}
            views={views}
            editedLines={editedLines}
            lineActions={lineActions}
            onCellComment={sheetComment(onSelectionComment)}
            showEarlier={showEarlier}
            newerLines={newerLines}
          />
        );
      }
      case "unsupported":
        return unusable(
          "ticketd can’t preview this file. Export it to open it in another app.",
        );
    }
  };
  return (
    <div
      ref={scrollerRef}
      className="attachment-preview-stage"
      role="region"
      aria-label={title}
      tabIndex={0}
      onKeyDown={(event) => keysRef.current?.(event)}
      data-picture={picture && !broken ? "" : undefined}
      data-pdf={preview.kind === "pdf" ? "" : undefined}
      data-report={preview.kind === "html" ? "" : undefined}
      data-text={
        preview.kind === "text" ||
        preview.kind === "log" ||
        preview.kind === "csv"
          ? ""
          : undefined
      }
    >
      {onSelectionComment && preview.kind === "html" && !quickLook && (
        <WordsReview
          label={`Words in ${title}`}
          read={() => reportWords(preview.text)}
          onComment={(words) => commentOnWords(onSelectionComment, words)}
        />
      )}
      {pictureComments.editor}
      <div className="attachment-preview-canvas">{body()}</div>
      {preview.kind === "html" && views && (
        <ViewBar label="View">{views}</ViewBar>
      )}
    </div>
  );
}

function sheetComment(onComment: OnSelectionComment | undefined) {
  return (
    onComment &&
    ((sheet: string, range: string) =>
      onComment({ kind: "cells", sheet, range }, `Comment on ${range}`))
  );
}

function commentOnWords(
  onComment: OnSelectionComment,
  { start, end, excerpt }: WordSelection,
  page: number | null = null,
) {
  onComment(
    { kind: "words", page, start, end },
    "Comment on selected words",
    excerpt,
  );
}

function wordsComment(onComment: OnSelectionComment | undefined) {
  return (
    onComment && ((words: WordSelection) => commentOnWords(onComment, words))
  );
}

/** "Save as Artifact…" in a File's toolbar, where the app can save one. */
function SaveChatFile({
  file,
  iconOnly,
}: {
  file: ChatArtifactFile;
  iconOnly?: boolean;
}) {
  const save = useSaveChatFile()(file);
  if (!save) return null;
  return iconOnly ? (
    <IconButton label="Save as Artifact…" size="icon-compact" onClick={save}>
      <Package aria-hidden />
    </IconButton>
  ) : (
    <Button type="button" variant="ghost" size="compact" onClick={save}>
      Save as Artifact…
    </Button>
  );
}

function SentStage({
  chatId,
  tab,
  canReview,
  onShowDraft,
  quickLook,
  readingPosition,
  review,
}: {
  chatId: string;
  tab: Extract<OwnerTab, { kind: "sent" }>;
  canReview: boolean;
  onShowDraft?: (() => void) | undefined;
  quickLook?: boolean | undefined;
  readingPosition?: Ref<QuickLookReadingPosition> | undefined;
  review?: { onShowDraft: (() => void) | undefined } | undefined;
}) {
  const client = useChatClient();
  const selections = useSelectionComments(
    canReview ? chatId : undefined,
    {
      kind: "sent",
      id: tab.file.id,
      name: tab.file.name || tab.title,
    },
    onShowDraft,
  );
  const read = useCallback(
    () => client.attachmentPreview(chatId, tab.file.id),
    [client, chatId, tab.file.id],
  );
  const { result, attempt, retry } = useStageRead(read, "load the preview");
  return (
    <InsetStage
      path={tab.file.name || tab.title}
      action={
        <>
          <SaveChatFile file={{ kind: "sent", id: tab.file.id }} />
          <FileAction
            actionKey={`sent:${chatId}:${tab.key}`}
            label="Export…"
            verb={`export “${tab.file.name}”`}
            onClick={() => client.exportAttachment(chatId, tab.file)}
          />
        </>
      }
    >
      {selections.form}
      {!result ? (
        <PreviewLoading />
      ) : "failure" in result ? (
        <FailureState failure={result.failure} onRetry={retry} />
      ) : (
        <SharedFilePreview
          title={tab.file.name || tab.title}
          readEntry={async (path) =>
            localFilePreviewSchema.parse(
              await invoke("chat_attachment_zip_entry", {
                chatId,
                attachmentId: tab.file.id,
                path,
              }),
            )
          }
          preview={
            result.value.kind === "view" ? result.value.view : result.value
          }
          attempt={attempt}
          retry={retry}
          onSelectionComment={selections.select}
          quickLook={quickLook}
          readingPosition={readingPosition}
          pictureReview={
            review && {
              chatId,
              title: tab.file.name || tab.title,
              source: { kind: "sent", id: tab.file.id },
              onShowDraft: review.onShowDraft,
            }
          }
        />
      )}
    </InsetStage>
  );
}

function DiffStage({
  chatId,
  tab,
  canReview,
  onShowDraft,
}: {
  chatId: string;
  tab: Extract<OwnerTab, { kind: "diff" }>;
  canReview: boolean;
  onShowDraft?: (() => void) | undefined;
}) {
  const client = useChatClient();
  const commitVersion = useChatGitCommitVersion(chatId);
  const read = useCallback(() => {
    void commitVersion;
    return client.fileDiff(chatId, tab.path, tab.toolId);
  }, [client, chatId, tab.path, tab.toolId, commitVersion]);
  const { result, retry } = useStageRead(read, "show the diff");
  const diff = result && "value" in result ? result.value : null;
  const path = withoutVerbatim(diff?.path ?? tab.path);
  let added = 0;
  let removed = 0;
  for (const hunk of diff?.hunks ?? []) {
    for (const line of hunk.lines) {
      if (line.kind === "add") added += 1;
      if (line.kind === "remove") removed += 1;
    }
  }
  return (
    <InsetStage
      onSurface
      header={
        <div className="diff-stage-header">
          <Tooltip content={path}>
            <bdo className="diff-stage-path" dir="ltr" tabIndex={0}>
              {path}
            </bdo>
          </Tooltip>
          {(added > 0 || removed > 0) && (
            <span className="diff-stage-stats">
              <span aria-hidden className="text-icon-positive">
                +{added}
              </span>
              <span aria-hidden className="text-(--error-foreground)">
                −{removed}
              </span>
              <span className="sr-only">
                Added lines {added}, removed lines {removed}
              </span>
            </span>
          )}
          <SaveChatFile file={{ kind: "path", path: tab.path }} iconOnly />
          <FileAction
            actionKey={`diff:${chatId}:${tab.key}`}
            label="Open externally"
            icon={<ArrowUpRight aria-hidden />}
            verb={`open “${tab.title}”`}
            onClick={() => client.openFile(chatId, tab.path)}
          />
        </div>
      }
    >
      {!result ? (
        <PreviewLoading />
      ) : "failure" in result ? (
        <FailureState failure={result.failure} onRetry={retry} />
      ) : (
        <InlineDiffView
          diff={result.value}
          showFileHeaders={false}
          variant="chat"
          chatId={chatId}
          canReview={canReview}
          reviewPath={tab.path}
          reviewToolId={tab.toolId}
          onShowDraft={onShowDraft}
          targetLine={tab.line}
          jumpId={tab.jumpId}
        />
      )}
    </InsetStage>
  );
}

function RecordedTurnStage({
  chatId,
  tab,
  live,
  canReview,
  onShowDraft,
}: {
  chatId: string;
  tab: Extract<OwnerTab, { kind: "turn-changes" }>;
  live: boolean;
  canReview: boolean;
  onShowDraft?: (() => void) | undefined;
}) {
  const client = useChatClient();
  const [choice, setChoice] = useState<{
    jumpId: number | undefined;
    scope: string;
  }>();
  const [commitId, setCommitId] = useState<string>();
  const scope = choice?.jumpId === tab.jumpId ? choice?.scope : undefined;
  const setScope = (scope: string) => setChoice({ jumpId: tab.jumpId, scope });
  const read = useCallback(
    () =>
      client.turnChanges(chatId, tab.toolId ?? null, scope ?? tab.comparison),
    [client, chatId, tab.toolId, scope, tab.comparison],
  );
  const { result, retry, refreshFailed } = useStageRead(
    read,
    "read the changes",
    live,
  );
  const changes = result && "value" in result ? result.value : undefined;
  const current = changes?.choices?.find(
    (choice) => choice.id === changes.selected,
  );
  const validCommit = /^[0-9a-f]{7,64}$/i.test(commitId?.trim() ?? "");
  const comparisonControls = current && (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            type="button"
            variant="ghost"
            size="compact"
            className="min-w-0 max-w-full"
          >
            <span className="truncate">{current.label}</span>
            <ChevronDown aria-hidden />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start">
          <DropdownMenuRadioGroup
            value={scope ?? current.id}
            onValueChange={setScope}
          >
            {changes?.choices?.map((choice) => (
              <DropdownMenuRadioItem key={choice.id} value={choice.id}>
                <span className="wrap-anywhere">{choice.label}</span>
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
          {changes?.choices?.some((choice) => choice.id === "uncommitted") && (
            <DropdownMenuItem onSelect={() => setCommitId("")}>
              Find commit…
            </DropdownMenuItem>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
      <DialogShell
        open={commitId !== undefined}
        onOpenChange={(open) => {
          if (!open) setCommitId(undefined);
        }}
        title="Find commit"
        size="sm"
        primaryLabel="Show changes"
        blockedReason={
          validCommit ? null : "Enter 7 to 64 hexadecimal characters."
        }
        onSubmit={() => {
          if (!validCommit || !commitId) return;
          setScope("commit:" + commitId.trim());
          setCommitId(undefined);
        }}
      >
        <Input
          aria-label="Commit ID"
          placeholder="Commit ID"
          value={commitId ?? ""}
          onChange={(event) => setCommitId(event.target.value)}
        />
      </DialogShell>
      {refreshFailed && (
        <span role="status" className="text-muted-foreground">
          Waiting to refresh changes
        </span>
      )}
    </>
  );
  return (
    <InsetStage>
      {!result ? (
        <PreviewLoading />
      ) : "failure" in result ? (
        <>
          <FailureState failure={result.failure} onRetry={retry} />
          {scope?.startsWith("commit:") && (
            <Button variant="ghost" onClick={() => setScope("chat")}>
              Back to Whole Chat
            </Button>
          )}
        </>
      ) : (
        <TurnChangesStage
          changes={result.value}
          commentChatId={canReview ? chatId : undefined}
          commentToolId={tab.toolId}
          onShowDraft={onShowDraft}
          comparisonControls={comparisonControls}
          path={scope === undefined ? tab.path : undefined}
          jumpId={scope === undefined ? tab.jumpId : undefined}
          onShowUncommitted={
            changes?.choices?.some((choice) => choice.id === "uncommitted")
              ? () => setScope("uncommitted")
              : undefined
          }
        />
      )}
    </InsetStage>
  );
}

export function TicketCommitStage({
  ticketId,
  evidenceId,
}: {
  ticketId: string;
  evidenceId: string;
}) {
  const client = useChatClient();
  const read = useCallback(
    () => client.ticketCommitChanges(ticketId, evidenceId),
    [client, ticketId, evidenceId],
  );
  const { result, retry } = useStageRead(read, "read the commit");
  return (
    <InsetStage>
      {!result ? (
        <PreviewLoading />
      ) : "failure" in result ? (
        <FailureState failure={result.failure} onRetry={retry} />
      ) : (
        <TurnChangesStage
          changes={result.value}
          path={undefined}
          jumpId={undefined}
          allowCurrentFile={false}
        />
      )}
    </InsetStage>
  );
}

const pullRequestChangesSchema = z.object({
  changes: turnChangesSchema,
  commits_incomplete: z.boolean(),
});

export function PullRequestStage({
  owner,
  tab,
}: {
  owner: MainObjectOwner;
  tab: Extract<TabTarget, { kind: "pull-request" }>;
}) {
  const { kind, id } = owner;
  const { request, evidenceId } = tab;
  const [commit, setCommit] = useState<string | null>(null);
  const statusLine = useStatusLine();
  const read = useCallback(
    async () =>
      pullRequestChangesSchema.parse(
        await invokeBridge("pull_request_changes", {
          source: {
            kind,
            id,
            ...(kind === "ticket" && { evidence_id: evidenceId }),
          },
          request,
          commit,
        }),
      ),
    [kind, id, evidenceId, request, commit],
  );
  const { result, setResult, retry } = useStageRead(
    read,
    "read the pull request changes",
  );
  const select = (value: string | null) => {
    if (commit === value) return;
    setResult(undefined);
    setCommit(value);
  };
  const github = githubPullRequestLink(request);
  const external = github && (
    <Button
      type="button"
      size="compact"
      variant="ghost"
      onClick={() => {
        void workspaceClient.openLink(github).catch(() =>
          statusLine.show({
            tone: "error",
            message: "Couldn't open GitHub",
          }),
        );
      }}
    >
      Open on GitHub <ArrowUpRight aria-hidden />
    </Button>
  );
  const value = result && "value" in result ? result.value : undefined;
  const choices = value?.changes.choices ?? [];
  const current = choices.find(
    (choice) => choice.id === value?.changes.selected,
  );
  const controls = current && (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="compact"
          className="min-w-0 max-w-full"
        >
          <span className="truncate">{current.label}</span>
          <ChevronDown aria-hidden />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        <DropdownMenuRadioGroup
          value={current.id}
          onValueChange={(value) =>
            select(value === "pull_request" ? null : value)
          }
        >
          {choices.map((choice) => (
            <DropdownMenuRadioItem key={choice.id} value={choice.id}>
              <span className="wrap-anywhere">{choice.label}</span>
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
  return (
    <InsetStage
      header={
        <div className="file-stage-toolbar">
          {controls}
          {external}
        </div>
      }
    >
      {!result ? (
        <PreviewLoading />
      ) : "failure" in result ? (
        <>
          <FailureState
            failure={pullRequestFailure(result.failure)}
            onRetry={retry}
          />
          {commit && (
            <Button variant="ghost" onClick={() => select(null)}>
              Back to whole pull request
            </Button>
          )}
        </>
      ) : (
        <>
          {result.value.commits_incomplete && (
            <p className="border-b px-3 py-2 text-muted-foreground">
              Some commits are unavailable here. Open on GitHub to see the full
              list.
            </p>
          )}
          <TurnChangesStage
            changes={result.value.changes}
            path={undefined}
            jumpId={undefined}
            allowCurrentFile={false}
          />
        </>
      )}
    </InsetStage>
  );
}

function pullRequestFailure(failure: FailureDescription): FailureDescription {
  let sentence = failure.sentence;
  switch (failure.code) {
    case "unauthenticated":
      sentence =
        "Sign in with the GitHub CLI, or choose an available login in Source Control settings. Then try again.";
      break;
    case "not_found":
    case "forbidden":
      sentence =
        "The pull request or commit may be unavailable to this account. Use a GitHub login with access to the repository.";
      break;
    case "unavailable":
      sentence = /gitHub CLI|pull request changed/i.test(failure.details)
        ? failure.details
        : "Check your connection to GitHub and try again.";
      break;
  }
  return { ...failure, sentence, action: "retry" };
}

function LocalImageStage({
  chatId,
  tab,
  review,
}: {
  chatId: string;
  tab: Extract<OwnerTab, { kind: "image" }>;
  review?: { onShowDraft: (() => void) | undefined } | undefined;
}) {
  const client = useChatClient();
  const read = useCallback(
    async () =>
      chatImageSource.parse(await client.readLocalImage(chatId, tab.path)),
    [client, chatId, tab.path],
  );
  const { result, retry, attempt } = useStageRead(read, "load the image");
  return (
    <InsetStage
      action={<SaveChatFile file={{ kind: "path", path: tab.path }} />}
    >
      {!result ? (
        <PreviewLoading />
      ) : "failure" in result ? (
        <FailureState failure={result.failure} onRetry={retry} />
      ) : (
        <SnapshotStage
          title={tab.title}
          preview={{ kind: "image", src: result.value }}
          attempt={attempt}
          retry={retry}
          pictureReview={
            review && {
              chatId,
              title: tab.title,
              source: { kind: "local", path: tab.path },
              onShowDraft: review.onShowDraft,
            }
          }
        />
      )}
    </InsetStage>
  );
}

type WorkingFileStageProps = {
  chatId: string;
  folder: string | undefined;
  tab: WorkingFile;
  active: boolean;
  items: readonly TranscriptItem[];
  onShowDraft?: (() => void) | undefined;
  canReview: boolean;
};

function WorkingFileStage(props: WorkingFileStageProps) {
  const comments = useLineCommentRows(
    props.canReview ? props.chatId : undefined,
    props.onShowDraft,
  );
  return (
    <WorkingFilePreview
      key={props.tab[clickedPreview]?.id}
      {...props}
      comments={comments}
    />
  );
}

function WorkingFilePreview({
  chatId,
  folder,
  tab,
  active,
  items,
  onShowDraft,
  canReview,
  comments,
}: WorkingFileStageProps & {
  comments: ReturnType<typeof useLineCommentRows>;
}) {
  const client = useChatClient();
  const { path, title, line, jumpId } = tab;
  const clicked = tab[clickedPreview];
  const current =
    clicked?.chatId === chatId && clicked.path === path ? clicked : undefined;
  const read = useCallback(async () => {
    if (!current) return client.previewLocalFile(chatId, path);
    if ("error" in current) throw current.error;
    return current.value;
  }, [client, chatId, path, current]);
  const release = useCallback(
    (opened: LocalFilePreview) => {
      const receipt = opened.refresh_id ?? opened.archive_id;
      if (receipt)
        void client.closeFilePreview(chatId, receipt).catch(() => {});
    },
    [chatId, client],
  );
  const { result, setResult, attempt, retry } = useStageRead(
    read,
    "show the file",
    false,
    current ? undefined : release,
  );
  const file = result && "value" in result ? result.value : undefined;
  const revision = file?.revision;
  const imageSource = file?.kind === "image" ? file.src : undefined;
  const [imageSize, setImageSize] = useState<{
    source: string;
    size: Size;
  }>();
  if (imageSize && imageSize.source !== imageSource) setImageSize(undefined);
  const selections = useSelectionComments(
    canReview ? chatId : undefined,
    revision ? { kind: "file", path, revision } : undefined,
    onShowDraft,
  );
  const lineActions =
    comments && revision
      ? {
          action: (line: number, text: string) =>
            comments.action({
              source: { kind: "file", path },
              path,
              revision,
              line,
              text,
              side: "new",
            }),
          editor: (line: number, text: string) =>
            comments.editor({
              source: { kind: "file", path },
              path,
              revision,
              line,
              text,
              side: "new",
            }),
        }
      : undefined;
  const refreshId = file?.refresh_paused ? undefined : file?.refresh_id;
  const viewedVersion = file?.refresh_version;
  const open = useContext(CurrentFileOpener);
  const { readAt, change, marked } = useWorkingFileHistory(
    client,
    chatId,
    items,
    path,
    active && file?.kind === "text" ? file.text : undefined,
    folder,
  );
  const failedRefresh = useCallback(
    (error: unknown) => {
      setResult((current) => {
        if (
          current &&
          "failure" in current &&
          (current.missing || current.replaced)
        )
          return current;
        return {
          failure: describeFailure(error, "refresh the file"),
          missing: error instanceof ChatError && error.code === "gone",
          replaced: error instanceof ChatError && error.code === "replaced",
        };
      });
    },
    [setResult],
  );
  useEffect(() => {
    if (!active || !refreshId) return;
    let shown = true;
    let timer: ReturnType<typeof setTimeout>;
    const check = async () => {
      try {
        const next = await client.refreshFile(
          chatId,
          refreshId,
          undefined,
          viewedVersion,
        );
        if (!shown) return;
        if (next) {
          setResult((current) =>
            current && "failure" in current ? current : { value: next },
          );
        }
        if (
          !next ||
          (next.refresh_id === refreshId &&
            next.refresh_version === viewedVersion)
        )
          timer = setTimeout(check, 1500);
      } catch (error) {
        if (!shown) return;
        failedRefresh(error);
      }
    };
    timer = setTimeout(check, 1500);
    return () => {
      shown = false;
      clearTimeout(timer);
    };
  }, [
    active,
    chatId,
    client,
    failedRefresh,
    refreshId,
    setResult,
    viewedVersion,
  ]);
  const [scoped, setScoped] = useState(false);
  const hasFile = file !== undefined;
  useEffect(() => {
    if (!current || !hasFile) return;
    let active = true;
    void client.hasLocalFile(chatId, path).then(
      (found) => {
        if (active) setScoped(found === true);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [current, hasFile, client, chatId, path]);
  const [layout, setLayout] = useState<{
    jump: number | undefined;
    source: boolean;
  }>();
  const [openFailure, setOpenFailure] = useState<FailureDescription>();
  const playback = current?.playback;
  const outsideReceipt = current && !scoped ? file?.refresh_id : undefined;
  const canOpenExternally =
    file !== undefined &&
    (!current ||
      scoped ||
      playback !== undefined ||
      outsideReceipt !== undefined);
  const openExternally = () => {
    setOpenFailure(undefined);
    const result =
      playback && file?.kind === "recording"
        ? client.openFile(chatId, path, false, file.recording_id)
        : outsideReceipt
          ? client.openFile(chatId, path, false, undefined, outsideReceipt)
          : client.openFile(chatId, path);
    void result.catch((error: unknown) =>
      setOpenFailure(describeFailure(error, `open “${title}”`)),
    );
  };
  const page = useRef<HTMLDivElement>(null);
  const retainViewFocus = useRef(false);
  const selectedView = useCallback((button: HTMLButtonElement | null) => {
    if (button && retainViewFocus.current) {
      retainViewFocus.current = false;
      button.focus({ preventScroll: true });
    }
  }, []);
  const markdown = file?.kind === "text" && /\.(?:md|markdown)$/i.test(title);
  const source =
    layout && layout.jump === jumpId ? layout.source : line !== undefined;
  const views = (markdown || file?.kind === "html") && (
    <ViewBarGroup label="View">
      {(["Page", "Source"] as const).map((label, index) => (
        <Button
          key={label}
          variant="ghost"
          size="compact"
          aria-pressed={source === (index === 1)}
          ref={source === (index === 1) ? selectedView : undefined}
          onClick={(event) => {
            if (source === (index === 1)) return;
            retainViewFocus.current =
              document.activeElement === event.currentTarget;
            setLayout({ jump: jumpId, source: index === 1 });
          }}
        >
          {label}
        </Button>
      ))}
    </ViewBarGroup>
  );
  const lineJump = useMemo(
    () => (line === undefined ? undefined : { line, id: jumpId }),
    [line, jumpId],
  );
  useLayoutEffect(() => {
    if (
      page.current?.closest(
        "[data-chat-file-preview], [data-tab-stage-active]",
      ) === document.activeElement
    ) {
      page.current?.focus({ preventScroll: true });
    }
  }, [result, source]);
  const bytes =
    file?.kind === "log" || file?.kind === "recording"
      ? file.total_bytes
      : file?.size;
  const changedAt =
    file?.modified_ms !== undefined &&
    new Date(file.modified_ms).toLocaleTimeString(undefined, {
      hour: "numeric",
      minute: "2-digit",
    });
  const dimensions =
    imageSize?.source === imageSource && imageSize
      ? `${imageSize.size.width} × ${imageSize.size.height}`
      : undefined;
  const metadata = [
    bytes !== undefined && formatSize(bytes),
    changedAt && `Changed ${changedAt}`,
    dimensions,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <InsetStage
      path={path}
      metadata={metadata}
      action={
        <>
          {change && open && (
            <Button
              type="button"
              variant="ghost"
              size="compact"
              onClick={(event) =>
                open(
                  turnChangesTarget(
                    change.id,
                    change.scope,
                    change.file.open_path,
                  ),
                  event.currentTarget,
                )
              }
            >
              Changes
              {change.file.added_lines != null &&
                change.file.removed_lines != null && (
                  <>
                    {" "}
                    <ChangeCounts
                      counts={{
                        added: change.file.added_lines,
                        removed: change.file.removed_lines,
                      }}
                    />
                  </>
                )}
            </Button>
          )}
          <FileActionsMenu>
            <DropdownMenuItem
              disabled={!canOpenExternally}
              onSelect={openExternally}
            >
              <ArrowUpRight aria-hidden />
              Open externally
            </DropdownMenuItem>
          </FileActionsMenu>
        </>
      }
    >
      {selections.form}
      {openFailure && <FailureState size="inline" failure={openFailure} />}
      {comments?.detached((source) =>
        source.kind === "file" && source.path === path ? revision : undefined,
      )}
      {file?.modified_ms !== undefined &&
        readAt !== undefined &&
        file.modified_ms > readAt && (
          <div className="px-4 py-2 text-muted-foreground" role="status">
            Changed since the agent read it
          </div>
        )}
      {!result ? (
        <PreviewLoading />
      ) : "failure" in result ? (
        result.missing ? (
          <EmptyState
            anchor="center"
            icon={<File aria-hidden />}
            title="File no longer available"
            description="The original file was removed or moved."
            action={
              onShowDraft && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    if (
                      draftOf(client, chatId).appendText(
                        `Please share ${title} again.`,
                      )
                    )
                      onShowDraft();
                  }}
                >
                  Ask for it again
                </Button>
              )
            }
          />
        ) : result.replaced ? (
          <EmptyState
            anchor="center"
            icon={<File aria-hidden />}
            title="The original file changed"
            description="A different file now has this name. Open it again to see the new file."
          />
        ) : current &&
          "error" in current &&
          current.error instanceof ChatError &&
          current.error.code === "not_regular_file" ? (
          <FileUnavailable>
            Only ordinary files can be previewed.
          </FileUnavailable>
        ) : current ? (
          <FailureState failure={result.failure} />
        ) : (
          <FailureState failure={result.failure} onRetry={retry} />
        )
      ) : result.value.kind === "unsupported" ? (
        <FileUnavailable>This file opens in another app.</FileUnavailable>
      ) : result.value.kind === "unreadable" ? (
        <FileUnavailable>
          {result.value.reason}{" "}
          {canOpenExternally && (
            <Button
              type="button"
              variant="link"
              size="compact"
              onClick={openExternally}
            >
              Open externally
            </Button>
          )}
        </FileUnavailable>
      ) : result.value.kind === "word" ? (
        <WordPage
          key={revision}
          title={title}
          page={result.value.page}
          onWordComment={wordsComment(selections.select)}
        />
      ) : result.value.kind === "archive" ? (
        <WorkingArchiveStage
          key={result.value.archive_id}
          chatId={chatId}
          title={title}
          archive={result.value}
        />
      ) : result.value.kind === "spreadsheet" ? (
        result.value.content.kind === "workbook" &&
        result.value.content.sheets.length > 0 ? (
          <Sheets
            key={revision}
            name={title}
            sheets={result.value.content.sheets}
            onComment={sheetComment(selections.select)}
          />
        ) : (
          <FileUnavailable>
            {result.value.content.kind === "unreadable"
              ? result.value.content.reason
              : "This workbook has no visible sheets."}{" "}
            Open it in its app.
          </FileUnavailable>
        )
      ) : result.value.kind === "presentation" ? (
        result.value.content.kind === "deck" ? (
          <Slides name={title} deck={result.value.content.deck} />
        ) : (
          <FileUnavailable>
            {result.value.content.reason} Open it in its app.
          </FileUnavailable>
        )
      ) : result.value.kind === "log" ? (
        <WorkingLogStage
          key={`${chatId}/${path}/${attempt}`}
          title={title}
          chatId={chatId}
          firstPage={result.value}
          retry={retry}
          attempt={attempt}
          onLost={failedRefresh}
        />
      ) : result.value.kind === "recording" ? (
        <WorkingRecordingStage
          key={result.value.recording_id}
          title={title}
          chatId={chatId}
          recording={result.value}
          playback={playback}
          active={active}
          openExternally={canOpenExternally ? openExternally : undefined}
        />
      ) : result.value.kind === "text" && markdown && !source ? (
        <div
          ref={page}
          className="attachment-preview-stage working-page"
          role="region"
          aria-label={title}
          tabIndex={0}
        >
          <div className="markdown-document">
            <ReactMarkdown
              remarkPlugins={[remarkGfm]}
              components={{
                a: ({ href, children }) =>
                  href && /^https?:\/\//i.test(href) ? (
                    <ExternalLink href={href}>{children}</ExternalLink>
                  ) : (
                    <span>{children}</span>
                  ),
                img: ({ src, alt }) =>
                  src && /^https?:\/\//i.test(src) ? (
                    <ExternalLink href={src}>{alt || src}</ExternalLink>
                  ) : (
                    <span>{alt}</span>
                  ),
              }}
            >
              {result.value.text}
            </ReactMarkdown>
          </div>
          <ViewBar label="View">{views}</ViewBar>
        </div>
      ) : (
        <SnapshotStage
          key={
            result.value.kind === "html" || result.value.kind === "pdf"
              ? revision
              : undefined
          }
          title={title}
          preview={
            result.value.kind === "csv" ||
            (result.value.kind === "html" && source)
              ? { kind: "text", text: result.value.text }
              : result.value
          }
          attempt={attempt}
          retry={retry}
          lineJump={lineJump}
          lineActions={lineActions}
          onSelectionComment={selections.select}
          language={languageOf(path)}
          views={views}
          workingFile
          onImageSize={
            imageSource
              ? (size) => setImageSize({ source: imageSource, size })
              : undefined
          }
          editedLines={marked}
          pictureReview={
            comments && {
              chatId,
              title,
              onShowDraft,
              source: {
                kind: "working",
                path,
                revision: result.value.revision,
                receipt: result.value.refresh_id,
              },
            }
          }
        />
      )}
    </InsetStage>
  );
}

function WorkingArchiveStage({
  chatId,
  title,
  archive,
}: {
  chatId: string;
  title: string;
  archive: Extract<LocalFilePreview, { kind: "archive" }>;
}) {
  const client = useChatClient();
  const { archive_id: id } = archive;
  return (
    <ArchiveStage
      title={title}
      archive={archive}
      readEntry={
        id ? (path) => client.previewArchiveEntry(chatId, id, path) : undefined
      }
    />
  );
}

type ArchiveEntryReader = (path: string) => Promise<LocalFilePreview>;

function ArchiveStage({
  title,
  archive,
  readEntry,
}: {
  title: string;
  archive: Extract<LocalFilePreview, { kind: "archive" }>;
  readEntry?: ArchiveEntryReader | undefined;
}) {
  const [entry, setEntry] = useState<string>();
  const select = useRef<string>(undefined);
  const back = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    if (entry) back.current?.focus();
    else if (select.current) {
      const buttons = list.current?.querySelectorAll("button");
      Array.from(buttons ?? [])
        .find((button) => button.value === select.current)
        ?.focus();
    }
  }, [entry]);
  if (entry && readEntry) {
    return (
      <>
        <div className="file-stage-toolbar">
          <Button
            ref={back}
            type="button"
            size="compact"
            variant="ghost"
            onClick={() => setEntry(undefined)}
          >
            {title}
          </Button>
          <FilePathLabel path={entry} />
        </div>
        <ArchiveEntryStage readEntry={readEntry} path={entry} />
      </>
    );
  }
  if (archive.entries.length === 0) {
    return <FileUnavailable>This ZIP archive has no files.</FileUnavailable>;
  }
  return (
    <div
      className="attachment-preview-stage overflow-auto p-4"
      role="region"
      aria-label={title}
    >
      <ul ref={list} className="m-0 list-none p-0">
        {archive.entries.map(({ path, size, modified_date }) => (
          <li key={path}>
            <Button
              type="button"
              variant="ghost"
              size="control"
              value={path}
              className="w-full justify-start"
              disabled={!readEntry}
              onClick={() => {
                select.current = path;
                setEntry(path);
              }}
            >
              <File aria-hidden />
              <Tooltip content={path}>
                <bdo dir="ltr" className="min-w-0 flex-1 truncate text-left">
                  {path}
                </bdo>
              </Tooltip>
              {modified_date && (
                <time
                  className="shrink-0 text-muted-foreground"
                  dateTime={modified_date}
                >
                  {modified_date}
                </time>
              )}
              <span className="w-16 shrink-0 text-right text-muted-foreground">
                {formatSize(size)}
              </span>
            </Button>
          </li>
        ))}
      </ul>
    </div>
  );
}

function ArchiveEntryStage({
  readEntry,
  path,
}: {
  readEntry: ArchiveEntryReader;
  path: string;
}) {
  const read = useCallback(() => readEntry(path), [readEntry, path]);
  const { result, retry, attempt } = useStageRead(read, "show the ZIP entry");
  if (!result) return <PreviewLoading />;
  if ("failure" in result)
    return <FailureState failure={result.failure} onRetry={retry} />;
  const preview = result.value;
  if (
    preview.kind === "archive" ||
    preview.kind === "recording" ||
    preview.kind === "unsupported"
  ) {
    return (
      <FileUnavailable>
        This file cannot be previewed inside the ZIP archive.
      </FileUnavailable>
    );
  }
  return (
    <SharedFilePreview
      title={path}
      preview={preview}
      attempt={attempt}
      retry={retry}
    />
  );
}

function WorkingRecordingStage({
  title,
  chatId,
  recording,
  playback,
  active,
  openExternally,
}: {
  title: string;
  chatId: string;
  recording: Extract<LocalFilePreview, { kind: "recording" }>;
  playback: (() => Promise<string>) | undefined;
  active: boolean;
  openExternally: (() => void) | undefined;
}) {
  const client = useChatClient();
  const id = recording.recording_id;
  const [url, setUrl] = useState<string>();
  const [failure, setFailure] = useState<string>();
  const release = useCallback(() => {
    if (!playback) void client.closeRecording(id).catch(() => {});
  }, [client, id, playback]);
  useEffect(() => {
    let mounted = true;
    let opened = false;
    // Strict Mode rehearses the effect before the one-time receipt is consumed.
    queueMicrotask(() => {
      if (!mounted) return;
      opened = true;
      void (playback ? playback() : client.openRecording(chatId, id)).then(
        (source) => {
          if (mounted) setUrl(source);
        },
        () => {
          if (mounted)
            setFailure(
              "The recording could not be opened. Open the file again to retry.",
            );
        },
      );
    });
    return () => {
      mounted = false;
      if (opened) release();
    };
  }, [client, chatId, id, playback, release]);
  if (failure)
    return (
      <EmptyState
        anchor="center"
        icon={<File aria-hidden />}
        title="Couldn’t play the recording"
        description={failure}
        action={
          openExternally && (
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={openExternally}
            >
              Open externally
            </Button>
          )
        }
      />
    );
  if (!url) return <PreviewLoading />;
  return (
    <div className="attachment-preview-stage" role="region" aria-label={title}>
      <div className="attachment-preview-canvas">
        <Media
          name={title}
          mime={recording.media_type}
          url={url}
          crossOrigin="anonymous"
          active={active}
          onError={() => {
            release();
            setFailure(
              "This recording may use a codec the desktop viewer cannot play.",
            );
          }}
        />
      </div>
    </div>
  );
}

function WorkingLogStage({
  title,
  chatId,
  firstPage,
  attempt,
  retry,
  onLost,
}: {
  title: string;
  chatId: string;
  firstPage: Extract<LocalFilePreview, { kind: "log" }>;
  attempt: number;
  retry: () => void;
  onLost: (error: unknown) => void;
}) {
  const client = useChatClient();
  const [loaded, setLoaded] = useState({ tail: firstPage, page: firstPage });
  if (loaded.tail !== firstPage) {
    setLoaded({
      tail: firstPage,
      page: extendLog(loaded.tail, loaded.page, firstPage),
    });
  }
  const { page } = loaded;
  const newer = page.total_bytes < firstPage.total_bytes;
  const [jump, setJump] = useState(0);
  const [loading, setLoading] = useState(false);
  const [failure, setFailure] = useState<FailureDescription>();
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);
  async function showEarlier() {
    const id = firstPage.refresh_id;
    if (!id || pending.current) return;
    const request = new AbortController();
    pending.current = request;
    setLoading(true);
    setFailure(undefined);
    try {
      const earlier = await client.refreshFile(
        chatId,
        id,
        page.start,
        firstPage.refresh_version,
      );
      if (request.signal.aborted) return;
      if (
        earlier?.kind !== "log" ||
        earlier.start >= page.start ||
        earlier.total_bytes !== firstPage.total_bytes
      )
        throw new Error("Earlier lines are unavailable.");
      setLoaded((current) =>
        current.tail !== firstPage
          ? current
          : {
              tail: firstPage,
              page: {
                ...page,
                start: earlier.start,
                text: earlier.text + page.text,
              },
            },
      );
    } catch (error) {
      if (request.signal.aborted) return;
      if (error instanceof ChatError) {
        if (error.code === "gone" || error.code === "replaced") {
          onLost(error);
          return;
        }
        if (error.code === "log_changed" && !firstPage.refresh_paused) return;
      }
      setFailure(describeFailure(error, "read earlier lines"));
    } finally {
      if (!request.signal.aborted) {
        pending.current = null;
        setLoading(false);
      }
    }
  }
  return (
    <>
      {failure && <FailureState size="inline" failure={failure} />}
      <SnapshotStage
        key={jump}
        title={title}
        preview={page}
        attempt={attempt}
        retry={retry}
        newerLines={newer}
        showEarlier={
          newer ? (
            <Button
              type="button"
              size="compact"
              variant="ghost"
              disabled={loading}
              onClick={() => {
                setLoaded({ tail: firstPage, page: firstPage });
                setFailure(undefined);
                setJump((value) => value + 1);
              }}
            >
              Show latest lines
            </Button>
          ) : (
            page.start > 0 &&
            firstPage.refresh_id && (
              <Button
                type="button"
                size="compact"
                variant="ghost"
                disabled={loading}
                onClick={() => void showEarlier()}
              >
                {loading ? "Reading earlier lines…" : "Show earlier lines"}
              </Button>
            )
          )
        }
      />
    </>
  );
}

type WorkingLogPage = Extract<LocalFilePreview, { kind: "log" }>;

function extendLog(
  previous: WorkingLogPage,
  loaded: WorkingLogPage,
  next: WorkingLogPage,
): WorkingLogPage {
  if (next.continued_from === previous.total_bytes) return loaded;
  if (
    next.total_bytes <= previous.total_bytes ||
    next.start < previous.start ||
    next.start >= previous.total_bytes
  )
    return next;
  const bytes = new TextEncoder().encode(previous.text);
  const overlap = new TextDecoder("utf-8", { ignoreBOM: true }).decode(
    bytes.subarray(next.start - previous.start),
  );
  if (!overlap || !next.text.startsWith(overlap)) return next;
  if (loaded.total_bytes < previous.total_bytes) return loaded;
  return {
    ...next,
    start: loaded.start,
    text: loaded.text + next.text.slice(overlap.length),
  };
}

function OutputStage({
  chatId,
  tab,
}: {
  chatId: string;
  tab: Extract<OwnerTab, { kind: "output" }>;
}) {
  const client = useChatClient();
  const read = useCallback(async () => {
    if (tab.toolId === undefined) return tab.output.text;
    const output = await client.stepOutput(chatId, tab.toolId);
    if (output === null) throw new Error("The full log is unavailable.");
    return output;
  }, [client, chatId, tab.toolId, tab.output.text]);
  const { result, retry } = useStageRead(read, "read the full command output");
  return (
    <div className="chat-file-stage chat-output-stage flex min-h-0 min-w-0 flex-1 flex-col bg-(--surface)">
      {tab.toolId && !result ? (
        <PreviewLoading />
      ) : result && "failure" in result ? (
        <FailureState failure={result.failure} onRetry={retry} />
      ) : (
        <OutputBox
          id={`log-preview-${tab.id}`}
          command={tab.output.command}
          output={result?.value ?? tab.output.text}
          expanded
          initialWrap={tab.output.wrap}
        />
      )}
    </div>
  );
}

export const ChatFileStage = memo(function ChatFileStage({
  chatId,
  folder,
  harnessId,
  tab,
  active = true,
  working = false,
  canReview = true,
  onShowDraft,
  items,
  quickLook,
  readingPosition,
}: {
  chatId: string;
  harnessId?: string;
  folder?: string | undefined;
  tab: OwnerTab;
  active?: boolean;
  working?: boolean;
  canReview?: boolean;
  onShowDraft?: (() => void) | undefined;
  items?: readonly TranscriptItem[];
  quickLook?: boolean | undefined;
  readingPosition?: Ref<QuickLookReadingPosition> | undefined;
}) {
  switch (tab.kind) {
    case "pull-request":
      return (
        <PullRequestStage owner={{ kind: "chat", id: chatId }} tab={tab} />
      );
    case "file":
      if (tab[pickedFileTab])
        return (
          <PickedFileStage tab={tab} active={active} canReview={canReview} />
        );
      return (
        <WorkingFileStage
          key={JSON.stringify([chatId, tab.key, tab.path])}
          chatId={chatId}
          folder={folder}
          tab={tab}
          active={active}
          canReview={canReview}
          onShowDraft={canReview ? onShowDraft : undefined}
          items={items ?? []}
        />
      );
    case "attachment":
      return (
        <WorkspaceStage
          key={tab.key}
          tab={tab}
          active={active}
          readingPosition={readingPosition}
          chatId={canReview && !quickLook ? chatId : undefined}
          onShowDraft={onShowDraft}
        />
      );
    case "sent":
      return (
        <SentStage
          key={tab.key}
          chatId={chatId}
          canReview={canReview}
          onShowDraft={onShowDraft}
          tab={tab}
          quickLook={quickLook}
          readingPosition={readingPosition}
          review={canReview && !quickLook ? { onShowDraft } : undefined}
        />
      );
    case "turn-changes":
      if (tab.proposalId) {
        const request = items?.find(
          (item) => item.kind === "request" && item.id === tab.proposalId,
        );
        const edits =
          request?.kind === "request" && request.state === "pending"
            ? request.proposed_edits
            : undefined;
        return edits?.length ? (
          <TurnChangesStage
            key={tab.key}
            proposed
            showLineNumbers={harnessId === "codex"}
            changes={{
              files: edits.map((diff, index) => ({
                anchor: String(index),
                path: diff.path,
                paths: [diff.path],
                from: null,
                incomplete: false,
                diffs: [diff],
              })),
              commands: [],
              incomplete: false,
            }}
            path={undefined}
            jumpId={undefined}
            allowCurrentFile={false}
          />
        ) : (
          <p className="p-4 text-muted-foreground">
            This approval is no longer waiting.
          </p>
        );
      }
      return (
        <RecordedTurnStage
          key={tab.key}
          chatId={chatId}
          tab={tab}
          live={active && working}
          canReview={canReview}
          onShowDraft={onShowDraft}
        />
      );
    case "diff":
      return (
        <DiffStage
          key={tab.key}
          chatId={chatId}
          tab={tab}
          canReview={canReview}
          onShowDraft={onShowDraft}
        />
      );
    case "output":
      return <OutputStage key={tab.key} chatId={chatId} tab={tab} />;
    case "background-task":
      return (
        <BackgroundTaskStage
          key={tab.key}
          chatId={chatId}
          taskId={tab.taskId}
          active={active}
        />
      );
    case "image":
      return tab.src ? (
        <InsetStage key={tab.key}>
          <SnapshotStage
            title={tab.title}
            preview={{ kind: "image", src: tab.src }}
            attempt={0}
            retry={() => {}}
          />
        </InsetStage>
      ) : (
        <LocalImageStage
          key={tab.key}
          chatId={chatId}
          tab={tab}
          review={canReview ? { onShowDraft } : undefined}
        />
      );
    case "document":
    case "pictures":
    case "record":
    case "terminal":
    case "browser":
      return null;
  }
});

export function PickedFileStage({
  tab,
  active,
  canReview = false,
}: {
  tab: Extract<OwnerTab, { kind: "file" }>;
  active: boolean;
  canReview?: boolean;
}) {
  const picked = tab[pickedFileTab];
  return picked ? (
    <PickedPreview
      key={picked.external_id ?? picked.recording_url ?? tab.key}
      picked={picked}
      path={tab.path}
      title={tab.title}
      active={active}
      canReview={canReview}
    />
  ) : null;
}

function PickedPreview({
  picked,
  path,
  title,
  active,
  canReview,
}: {
  picked: NonNullable<
    Extract<OwnerTab, { kind: "file" }>[typeof pickedFileTab]
  >;
  path: string;
  title: string;
  active: boolean;
  canReview: boolean;
}) {
  const [failed, setFailed] = useState(false);
  const [openFailure, setOpenFailure] = useState<FailureDescription>();
  const { view, recording_url: url, external_id: externalId } = picked;
  const archiveId = view.archive_id;
  return (
    <InsetStage
      path={path}
      action={
        externalId && (
          <Button
            variant="ghost"
            size="compact"
            onClick={() => {
              setOpenFailure(undefined);
              void invoke("chat_open_file", {
                chatId: "",
                path: "",
                refreshId: externalId,
              }).catch((error: unknown) =>
                setOpenFailure(describeFailure(error, `open “${title}”`)),
              );
            }}
          >
            Open externally
          </Button>
        )
      }
    >
      {openFailure && <FailureAlert size="compact" failure={openFailure} />}
      {canReview && (view.kind === "image" || view.kind === "svg") && (
        <p className="chat-fine px-3 py-2">
          Open a picture from the Chat’s folder or Files to comment on a spot.
        </p>
      )}
      {view.kind === "recording" ? (
        failed || !url ? (
          <FileUnavailable>Couldn’t play this recording.</FileUnavailable>
        ) : (
          <Media
            name={title}
            mime={view.media_type}
            url={url}
            onError={() => setFailed(true)}
            active={active}
            crossOrigin="anonymous"
          />
        )
      ) : view.kind === "unsupported" ? (
        <FileUnavailable>ticketd can’t preview this file.</FileUnavailable>
      ) : (
        <SharedFilePreview
          title={title}
          preview={view}
          readEntry={
            archiveId
              ? async (path) =>
                  localFilePreviewSchema.parse(
                    await invoke("chat_preview_archive_entry", {
                      chatId: "",
                      archiveId,
                      path,
                    }),
                  )
              : undefined
          }
          attempt={0}
          retry={() => {}}
        />
      )}
    </InsetStage>
  );
}

function SharedFilePreview({
  preview,
  title,
  readEntry,
  ...props
}: Omit<Parameters<typeof SnapshotStage>[0], "preview"> & {
  preview: Exclude<ChatAttachmentPreview, { kind: "view" }> | LocalFilePreview;
  readEntry?: ArchiveEntryReader | undefined;
}) {
  const [source, setSource] = useState(false);
  const markdown = preview.kind === "text" && /\.(?:md|markdown)$/i.test(title);
  const hasPage = markdown || preview.kind === "html";
  const views = hasPage && (
    <ViewBarGroup>
      <Button
        variant="ghost"
        size="compact"
        aria-pressed={!source}
        onClick={() => setSource(false)}
      >
        Page
      </Button>
      <Button
        variant="ghost"
        size="compact"
        aria-pressed={source}
        onClick={() => setSource(true)}
      >
        Source
      </Button>
    </ViewBarGroup>
  );
  if (preview.kind === "recording") {
    return <FileUnavailable>Open this recording in its app.</FileUnavailable>;
  }
  if (preview.kind === "archive") {
    return (
      <ArchiveStage title={title} archive={preview} readEntry={readEntry} />
    );
  }
  if (markdown && !source) {
    return (
      <div
        className="attachment-preview-stage working-page"
        role="region"
        aria-label={title}
        tabIndex={0}
      >
        <div className="markdown-document">
          <ReactMarkdown
            remarkPlugins={[remarkGfm]}
            components={{
              a: ({ href, children }) =>
                href && /^https?:\/\//i.test(href) ? (
                  <ExternalLink href={href}>{children}</ExternalLink>
                ) : (
                  <span>{children}</span>
                ),
              img: ({ src, alt }) =>
                src && /^https?:\/\//i.test(src) ? (
                  <ExternalLink href={src}>{alt || src}</ExternalLink>
                ) : (
                  <span>{alt}</span>
                ),
            }}
          >
            {preview.text}
          </ReactMarkdown>
        </div>
        <ViewBar label="View">{views}</ViewBar>
      </div>
    );
  }
  return (
    <SnapshotStage
      title={title}
      preview={
        preview.kind === "html" && source
          ? { kind: "text", text: preview.text }
          : preview
      }
      views={views}
      language={languageOf(title)}
      {...props}
    />
  );
}

const managedFileViewSchema = z.object({
  view: localFilePreviewSchema,
  archive_revision: z
    .string()
    .regex(/^[a-f0-9]{64}$/)
    .optional(),
});

async function readManagedFileView(
  workspace: string,
  id: string,
  drive: boolean,
  expectedLocator?: string,
) {
  return managedFileViewSchema.parse(
    await invoke("attachment_file_view", {
      workspace,
      id,
      drive,
      ...(expectedLocator !== undefined && { expectedLocator }),
    }),
  );
}

export function ManagedFileView({
  workspace,
  id,
  title,
  drive = false,
  expectedLocator,
  onSelectionComment,
}: {
  workspace: string;
  id: string;
  title: string;
  drive?: boolean;
  expectedLocator?: string | undefined;
  onSelectionComment?: OnSelectionComment | undefined;
}) {
  const read = useCallback(
    () => readManagedFileView(workspace, id, drive, expectedLocator),
    [workspace, id, drive, expectedLocator],
  );
  const { result, attempt, retry } = useStageRead(read, "load the preview");
  if (!result) return <PreviewLoading />;
  if ("failure" in result)
    return <FailureState failure={result.failure} onRetry={retry} />;
  const { view, archive_revision: revision } = result.value;
  return (
    <SharedFilePreview
      key={attempt}
      title={title}
      preview={view}
      onSelectionComment={onSelectionComment}
      readEntry={
        revision
          ? async (entry) =>
              managedFileViewSchema.parse(
                await invoke("attachment_file_view", {
                  workspace,
                  id,
                  drive,
                  entry,
                  revision,
                }),
              ).view
          : undefined
      }
      attempt={attempt}
      retry={retry}
    />
  );
}
