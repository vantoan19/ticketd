import {
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { AttachmentHistory } from "@/features/attachments/AttachmentHistory";
import {
  CompareFileVersions,
  FileCompareButton,
  type FileVersionPair,
} from "@/features/attachments/CompareFileVersions";
import { Tooltip } from "@/components/ui/tooltip";
import type { HtmlStageCommands } from "@/features/attachments/HtmlStage";
import { openHtmlFindShortcut } from "@/features/attachments/html-preview-keys";
import { PreviewStage } from "@/features/attachments/PreviewStage";
import {
  exportFile,
  openBlocked,
  storedBlocked,
} from "@/features/attachments/preview-actions";
import { usePreview } from "@/features/attachments/use-attachment-preview";
import { useHistoricalPreview } from "@/features/attachments/use-historical-preview";
import { attachments, type AttachmentRevision } from "@/lib/api/attachments";
import { homeRelative, withoutVerbatim } from "@/lib/paths";
import "@/features/attachments/attachment-preview.css";
import type { OwnerTab } from "./owner-tabs";

/** The File's version before the one it has now, where that is still held. */
function useEarlierVersion(id: string | undefined, attempt: number) {
  const [found, setFound] = useState<{ id: string; pair: FileVersionPair }>();
  useEffect(() => {
    if (!id) return;
    let ignore = false;
    void attachments.history(id).then(
      (revisions) => {
        const held = revisions.filter((revision) => !revision.expired_at);
        const now = held.find((revision) => revision.current);
        const before = held
          .filter((revision) => !revision.current)
          .sort((a, b) =>
            (b.saved_at ?? "").localeCompare(a.saved_at ?? ""),
          )[0];
        if (!ignore)
          setFound(now && before ? { id, pair: { before, now } } : undefined);
      },
      // History says why it cannot be read; without it there is no Compare.
      () => {},
    );
    return () => {
      ignore = true;
    };
  }, [id, attempt]);
  return found?.id === id ? found : undefined;
}

/** Read-only attachment preview stage shared by Ticket and Plan File tabs. */
export function AttachmentTabStage({
  tab,
  active,
}: {
  tab: Extract<OwnerTab, { kind: "attachment" }>;
  active: boolean;
}) {
  const current = usePreview(tab.target, undefined, active, {
    currentRequired: false,
  });
  const [history, setHistory] = useState(false);
  const [selection, setSelection] = useState<{
    id: string;
    revision: AttachmentRevision;
  }>();
  const [comparison, setComparison] = useState<{
    id: string;
    pair: FileVersionPair;
    anchor: HTMLButtonElement;
  }>();
  const picked =
    selection?.id === current.file?.id ? selection?.revision : undefined;
  const historical =
    picked?.current && !current.pinned ? undefined : (picked ?? current.pinned);
  const preview = useHistoricalPreview(current, historical, active);
  const comparing =
    comparison?.id === current.file?.id ? comparison : undefined;
  const comparedBefore = useHistoricalPreview(
    current,
    comparing?.pair.before,
    active,
  );
  const comparedNow = useHistoricalPreview(
    current,
    comparing?.pair.now,
    active,
  );
  const actionPreview = comparing ? comparedNow : preview;
  const { file, busy } = actionPreview;
  const waitingForNow =
    comparing !== undefined &&
    (!actionPreview.info ||
      file?.id !== `${comparing.id}~${comparing.pair.now.id}`);
  const managed =
    current.file?.kind === "local_snapshot" && !current.file.uploaded_copy;
  const root = useRef<HTMLDivElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const compareStage = useRef<HTMLDivElement>(null);
  const historyButton = useRef<HTMLButtonElement>(null);
  const compareButton = useRef<HTMLButtonElement>(null);
  const earlier = useEarlierVersion(
    // Only a File opened to be compared looks for what it was before.
    managed && tab.compare ? current.file?.id : undefined,
    current.attempt,
  );
  const asked = useRef<number>(undefined);
  const compare = (anchor: HTMLButtonElement | null) => {
    if (earlier && anchor) setComparison({ ...earlier, anchor });
  };
  // Opened as a proof, the File shows what changed without another click.
  const compareAsked = useEffectEvent(() => {
    if (!tab.compare || asked.current === tab.compare || !earlier) return;
    asked.current = tab.compare;
    compare(compareButton.current);
  });
  useEffect(() => {
    compareAsked();
  }, [tab.compare, earlier]);
  const htmlCommands = useRef<HtmlStageCommands>(null);
  const dismissTextFind = useRef<() => boolean>(null);
  const returnFocus = useRef<HTMLButtonElement | null>(null);

  function closeComparison() {
    if (!comparing) return;
    returnFocus.current = comparing.anchor;
    setComparison(undefined);
  }
  function closeHistory() {
    setHistory(false);
    historyButton.current?.focus({ preventScroll: true });
  }
  function dismissLayer() {
    if (comparing) {
      closeComparison();
      return true;
    }
    if (htmlCommands.current?.handleEscape() || dismissTextFind.current?.())
      return true;
    if (!history) return false;
    closeHistory();
    return true;
  }
  const onInspectorEscape = useEffectEvent((event: Event) => {
    if (dismissLayer()) event.preventDefault();
  });
  useLayoutEffect(() => {
    if (!active) return;
    if (comparing) {
      compareStage.current?.focus({ preventScroll: true });
    } else if (returnFocus.current) {
      const anchor = returnFocus.current;
      returnFocus.current = null;
      (anchor.isConnected ? anchor : historyButton.current)?.focus({
        preventScroll: true,
      });
    }
  }, [active, comparing]);
  useLayoutEffect(() => {
    if (!active) return;
    const host = root.current?.closest("[data-main-tabs-stage]");
    const dismissReaderLayer = (event: Event) => onInspectorEscape(event);
    host?.addEventListener("ticketd:inspector-escape", dismissReaderLayer);
    return () =>
      host?.removeEventListener("ticketd:inspector-escape", dismissReaderLayer);
  }, [active]);

  return (
    <div
      className="main-tab-file-stage"
      ref={root}
      onKeyDown={(event) => {
        if (event.defaultPrevented) return;
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          if (dismissLayer()) event.preventDefault();
          return;
        }
        openHtmlFindShortcut(event, htmlCommands.current);
      }}
    >
      {file && (
        <div className="main-tab-file-toolbar">
          {(() => {
            const filePath =
              file.kind === "external_reference"
                ? homeRelative(withoutVerbatim(file.locator))
                : file.original_filename || file.display_name;
            return (
              <Tooltip content={filePath} overflowOnly>
                <span className="main-tab-file-path">
                  {(() => {
                    const cut = Math.max(
                      filePath.lastIndexOf("/"),
                      filePath.lastIndexOf("\\"),
                    );
                    return cut < 0 ? (
                      filePath
                    ) : (
                      <>
                        <span className="main-tab-file-dir">
                          {filePath.slice(0, cut + 1)}
                        </span>
                        {filePath.slice(cut + 1)}
                      </>
                    );
                  })()}
                </span>
              </Tooltip>
            );
          })()}
          <div className="main-tab-file-actions">
            {comparing ? (
              <FileCompareButton pressed onClick={closeComparison} />
            ) : (
              earlier &&
              !history && (
                <Button
                  ref={compareButton}
                  variant="ghost"
                  size="compact"
                  aria-pressed={false}
                  onClick={(event) => compare(event.currentTarget)}
                >
                  <DesktopIcon name="Columns2" size={14} />
                  Compare
                </Button>
              )
            )}
            {!comparing && managed && (
              <Button
                ref={historyButton}
                variant="ghost"
                size="compact"
                aria-expanded={history}
                onClick={() => (history ? closeHistory() : setHistory(true))}
              >
                History
              </Button>
            )}
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={
                waitingForNow || busy || openBlocked(actionPreview) !== null
              }
              onClick={() =>
                void actionPreview.action("open the file", () =>
                  attachments.open(file.id),
                )
              }
            >
              Open externally
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={
                waitingForNow || busy || storedBlocked(actionPreview) !== null
              }
              onClick={() => exportFile(actionPreview, file)}
            >
              Export…
            </Button>
          </div>
        </div>
      )}
      <div className="main-tab-file-body">
        <div className="attachment-preview-main" hidden={Boolean(comparing)}>
          {preview.error && preview.info && !preview.awaited && (
            <FailureState failure={preview.error} />
          )}
          <PreviewStage
            stageRef={stage}
            stageTabIndex={0}
            preview={preview}
            htmlStageCommands={htmlCommands}
            dismissTextFind={dismissTextFind}
            htmlPreviewActive={active && !comparing}
            onHtmlEscape={() => {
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
        </div>
        {comparing && (
          <CompareFileVersions
            active={active}
            before={comparedBefore}
            now={comparedNow}
            pair={comparing.pair}
            stageRef={compareStage}
            onClose={closeComparison}
          />
        )}
        {managed && current.file && history && (
          <div className="main-tab-file-history" hidden={Boolean(comparing)}>
            <AttachmentHistory
              key={current.file.id}
              id={current.file.id}
              attempt={current.attempt}
              locator={current.file.locator}
              selected={historical?.id}
              onSelect={(revision) => {
                if (current.file)
                  setSelection({ id: current.file.id, revision });
              }}
              onCompare={(pair, anchor) => {
                if (current.file)
                  setComparison({ id: current.file.id, pair, anchor });
              }}
            />
          </div>
        )}
      </div>
    </div>
  );
}
