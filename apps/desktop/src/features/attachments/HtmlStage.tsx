import {
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
  type Ref,
} from "react";
import {
  ChevronDown,
  ChevronUp,
  RotateCw,
  Search,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { Input } from "@/components/ui/input";
import { Tooltip } from "@/components/ui/tooltip";
import { FailureState } from "@/components/ui/failure-alert";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  attachments,
  type Attachment,
  type HtmlPreviewSession,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { HtmlPagePicker } from "./HtmlPagePicker";
import { PreviewLoading } from "./PreviewState";
import { ViewBar, ViewBarGroup } from "./ViewBar";
import {
  useHtmlPreviewBridge,
  type HtmlPreviewFindResult,
} from "./html-preview-bridge";
import { stepZoom } from "./pdf-layout";

// Wait for the local response and bridge, without waiting on authored assets.
const HTML_RESPONSE_TIMEOUT = 45_000;
// A completed frame load without its bridge usually means the page was unavailable.
const HTML_BRIDGE_TIMEOUT = 1_500;
const PAGE_INSET = 16;

export type HtmlFindCommands = {
  open: () => void;
  close: () => boolean;
};

function previewPageBase(session: HtmlPreviewSession) {
  return `/p/${session.token}/`;
}

function previewPageUrl(session: HtmlPreviewSession, path: string) {
  const encodedPath = path.split("/").map(encodeURIComponent).join("/");
  return session.origin + previewPageBase(session) + encodedPath;
}

/** The iframe reveals its own text. The outer viewport may still clip the scaled page. */
function revealFindResult(
  result: HtmlPreviewFindResult,
  frame: HTMLIFrameElement,
  viewport: HTMLDivElement,
  scale: number,
) {
  if (!result.rect) return;
  const page = frame.getBoundingClientRect();
  const clip = viewport.getBoundingClientRect();
  const viewportScale = viewport.offsetWidth
    ? clip.width / viewport.offsetWidth
    : 1;
  const pageScale = frame.offsetWidth
    ? page.width / frame.offsetWidth
    : scale * viewportScale;
  const inset = PAGE_INSET * viewportScale;
  const reveal = (first: number, last: number, min: number, max: number) =>
    (first < min ? first - min : Math.max(0, last - max)) / viewportScale;
  const x = reveal(
    page.left + result.rect.left * pageScale,
    page.left + result.rect.right * pageScale,
    clip.left + inset,
    clip.right - inset,
  );
  const y = reveal(
    page.top + result.rect.top * pageScale,
    page.top + result.rect.bottom * pageScale,
    clip.top + inset,
    clip.bottom - inset,
  );
  if (x) viewport.scrollLeft += x;
  if (y) viewport.scrollTop += y;
}

type Loaded =
  | { key: string; session: HtmlPreviewSession; acknowledge: () => void }
  | { key: string; failure: FailureDescription };

/** A live HTML report, served from its own loopback origin. */
export function HtmlStage({
  workspace,
  file,
  attempt,
  onRetry,
  onEscape,
  findCommands,
}: {
  workspace: string;
  file: Attachment;
  attempt: number;
  findCommands?: Ref<HtmlFindCommands> | undefined;
  onRetry: () => void;
  onEscape?: (() => void) | undefined;
}) {
  const key = `${workspace}/${file.id}/${attempt}`;
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  useEffect(() => {
    let active = true;
    let session: HtmlPreviewSession | undefined;
    let responseTimeout: number | undefined;
    const acknowledge = () => window.clearTimeout(responseTimeout);
    const close = (token: string) => {
      // The desktop also expires abandoned sessions.
      void attachments.closeHtmlPreview(token).catch(() => {});
    };
    attachments.openHtmlPreview(workspace, file.id).then(
      (opened) => {
        if (active) {
          session = opened;
          if (!opened.pages.length)
            responseTimeout = window.setTimeout(() => {
              close(opened.token);
              session = undefined;
              setLoaded({
                key,
                failure: describeFailure(
                  new Error("The local HTML preview did not respond."),
                  "read the report",
                ),
              });
            }, HTML_RESPONSE_TIMEOUT);
          setLoaded({ key, session, acknowledge });
        } else {
          close(opened.token);
        }
      },
      (reason: unknown) => {
        if (active)
          setLoaded({
            key,
            failure: describeFailure(reason, "read the report"),
          });
      },
    );
    return () => {
      active = false;
      acknowledge();
      if (session) close(session.token);
    };
  }, [key, workspace, file.id]);

  const current = loaded?.key === key ? loaded : null;
  if (!current) return <PreviewLoading />;
  if ("failure" in current)
    return <FailureState failure={current.failure} onRetry={onRetry} />;
  return (
    <HtmlReport
      key={current.session.token}
      session={current.session}
      name={file.display_name}
      onEscape={onEscape}
      findCommands={findCommands}
      onLocation={current.acknowledge}
    />
  );
}

function HtmlReport({
  session,
  name,
  onEscape,
  onLocation: acknowledge,
  findCommands,
}: {
  session: HtmlPreviewSession;
  name: string;
  onEscape?: (() => void) | undefined;
  onLocation: () => void;
  findCommands?: Ref<HtmlFindCommands> | undefined;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const viewport = useRef<HTMLDivElement>(null);
  const [boundary, setBoundary] = useState<HTMLDivElement | null>(null);
  const start = decodeURIComponent(
    new URL(session.url).pathname.slice(previewPageBase(session).length),
  );
  const [activePath, setActivePath] = useState(start);
  const [request, setRequest] = useState({ path: start, revision: 0 });
  const [ready, setReady] = useState(false);
  const [loadedRevision, setLoadedRevision] = useState<number | null>(null);
  const frameLoaded = loadedRevision === request.revision;
  const [failedRevision, setFailedRevision] = useState<number | null>(null);
  const failed = failedRevision === request.revision;
  useEffect(() => {
    if (ready || (!session.pages.length && request.revision === 0)) return;
    const timer = window.setTimeout(
      () => setFailedRevision(request.revision),
      frameLoaded ? HTML_BRIDGE_TIMEOUT : HTML_RESPONSE_TIMEOUT,
    );
    return () => window.clearTimeout(timer);
  }, [ready, frameLoaded, request.revision, session.pages.length]);
  const largestResponsiveWidth = useRef(0);
  const [available, setAvailable] = useState({ width: 0, height: 0 });
  const [boardWidth, setBoardWidth] = useState<number | null>(null);
  const [manualZoom, setManualZoom] = useState<number | null>(null);
  useLayoutEffect(() => {
    const element = viewport.current;
    if (!element) return;
    const measure = () => {
      const width = Math.max(0, element.offsetWidth - 2 * PAGE_INSET);
      const height = Math.max(0, element.offsetHeight - 2 * PAGE_INSET);
      largestResponsiveWidth.current = Math.max(
        largestResponsiveWidth.current,
        width,
      );
      setAvailable((previous) =>
        previous.width === width && previous.height === height
          ? previous
          : { width, height },
      );
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  const renderWidth = Math.max(available.width, boardWidth ?? 0);
  const fit =
    available.width > 0 ? Math.min(1, available.width / renderWidth) : 1;
  const scale = manualZoom ?? fit;
  const smaller = stepZoom(scale, -1);
  const larger = stepZoom(scale, 1);
  const { show } = useStatusLine();
  const findInput = useRef<HTMLInputElement>(null);
  const findTrigger = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef<HTMLElement | null>(null);
  const [finding, setFinding] = useState(false);
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<HtmlPreviewFindResult | null>(null);
  const bridge = useHtmlPreviewBridge(session, frame, {
    onEscape: () => {
      if (!closeFind()) onEscape?.();
    },
    onOpenFind: () => openFind(frame.current),
    onFindResult: (result) => {
      if (!finding || !query) return;
      setMatches(result);
      if (frame.current && viewport.current)
        revealFindResult(result, frame.current, viewport.current, scale);
    },
    onMetrics: ({ width }) => {
      // A document's reported width includes its viewport. Expand once for an
      // overflowing page, without treating a resize or our expansion as new content.
      if (boardWidth === null && width > largestResponsiveWidth.current)
        setBoardWidth(width);
    },
    onLocation: (path) => {
      acknowledge();
      if (path !== activePath) {
        updatePage(path);
        setMatches(null);
      }
      setReady(true);
      if (finding && query) bridge.find(query);
    },
    onOpenExternal: (url) => {
      void attachments.openHtmlPreviewLink(session.token, url).catch(() => {
        show({ tone: "error", message: "Couldn't open the preview link." });
      });
    },
  });

  function updatePage(path: string) {
    setActivePath(path);
    setBoardWidth(null);
    largestResponsiveWidth.current = available.width;
  }
  function selectPage(path: string) {
    if (path !== activePath) updatePage(path);
    setReady(false);
    setMatches(null);
    setRequest((previous) => ({ path, revision: previous.revision + 1 }));
  }

  function openFind(opener = document.activeElement) {
    if (finding) {
      findInput.current?.focus();
      findInput.current?.select();
      return;
    }
    returnFocus.current =
      opener instanceof HTMLElement ? opener : findTrigger.current;
    setFinding(true);
  }
  function closeFind() {
    if (!finding) return false;
    bridge.clearFind();
    setMatches(null);
    setQuery("");
    setFinding(false);
    return true;
  }
  useImperativeHandle(findCommands, () => ({
    open: () => openFind(),
    close: closeFind,
  }));
  useLayoutEffect(() => {
    if (finding) {
      findInput.current?.focus({ preventScroll: true });
    } else if (returnFocus.current) {
      const opener = returnFocus.current;
      returnFocus.current = null;
      if (
        document.activeElement === document.body ||
        document.activeElement === null
      )
        (
          (opener.isConnected ? opener : null) ??
          (opener instanceof HTMLIFrameElement ? frame.current : null) ??
          findTrigger.current
        )?.focus({ preventScroll: true });
    }
  }, [finding]);

  function updateQuery(value: string) {
    setQuery(value);
    setMatches(null);
    if (value && ready) bridge.find(value);
    else if (!value) bridge.clearFind();
  }
  function step(direction: -1 | 1) {
    if (matches?.total) bridge.find(query, direction);
  }
  const matchCount = matches?.total
    ? `${matches.current} of ${matches.total}`
    : matches
      ? "0 matches"
      : "";
  const fileStart = activePath.lastIndexOf("/") + 1;
  const filename = activePath.slice(fileStart);
  const folder = activePath.slice(0, fileStart) || "/";
  return (
    <div ref={setBoundary} className="attachment-report">
      {finding && (
        <div
          className="attachment-report-find"
          role="search"
          aria-label="Find in page"
        >
          <div className="attachment-report-find-controls">
            <span className="view-bar-search">
              <Search aria-hidden="true" />
              <Input
                ref={findInput}
                className="h-7"
                aria-label="Find in page"
                placeholder="Find in page"
                autoComplete="off"
                spellCheck={false}
                maxLength={8192}
                value={query}
                onChange={(event) => updateQuery(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key !== "Enter") return;
                  event.preventDefault();
                  step(event.shiftKey ? -1 : 1);
                }}
              />
            </span>
            <span className="view-bar-of" role="status" aria-live="polite">
              {matchCount}
            </span>
            <IconButton
              label="Previous match"
              size="icon-compact"
              disabled={!matches?.total}
              onClick={() => step(-1)}
            >
              <ChevronUp />
            </IconButton>
            <IconButton
              label="Next match"
              size="icon-compact"
              disabled={!matches?.total}
              onClick={() => step(1)}
            >
              <ChevronDown />
            </IconButton>
            <IconButton
              label="Close find"
              size="icon-compact"
              onClick={closeFind}
            >
              <X />
            </IconButton>
          </div>
        </div>
      )}
      <div
        className="attachment-report-viewport"
        ref={viewport}
        data-page-failed={failed || undefined}
        role="region"
        aria-label="HTML page viewport"
        tabIndex={0}
        style={{ padding: PAGE_INSET }}
      >
        {failed ? (
          <FailureState
            failure={{
              code: "unknown",
              title: `Couldn't load ${filename}`,
              sentence: `The preview did not respond. Folder ${folder}.`,
              action: "retry",
              details: activePath,
            }}
            onRetry={() => selectPage(activePath)}
          />
        ) : (
          <div
            className="attachment-report-page"
            style={{
              width: renderWidth > 0 ? renderWidth * scale : undefined,
              height:
                available.height > 0 ? available.height * scale : undefined,
            }}
          >
            <iframe
              ref={frame}
              key={request.revision}
              className="attachment-report-frame"
              aria-label={`Report: ${name}`}
              sandbox="allow-scripts allow-same-origin allow-forms allow-modals"
              referrerPolicy="no-referrer"
              src={
                request.revision === 0
                  ? session.url
                  : previewPageUrl(session, request.path)
              }
              onLoad={() => {
                setLoadedRevision(request.revision);
                if (ready && finding && query && !matches?.total)
                  bridge.find(query);
              }}
              style={{
                width: renderWidth || undefined,
                height: available.height || undefined,
                transform: `scale(${scale})`,
              }}
            />
          </div>
        )}
      </div>
      <div className="attachment-report-dock">
        <ViewBar label="View">
          <OverlayBoundary element={boundary}>
            <HtmlPagePicker
              pages={session.pages}
              start={start}
              current={activePath}
              onSelect={selectPage}
            />
          </OverlayBoundary>
          <ViewBarGroup label="Zoom">
            <IconButton
              label="Zoom out"
              size="icon-compact"
              disabled={smaller === scale}
              onClick={() => setManualZoom(smaller)}
            >
              <ZoomOut />
            </IconButton>
            <Tooltip content="Actual size (100%)">
              <Button
                aria-label="Actual size (100%)"
                size="compact"
                variant="ghost"
                onClick={() => setManualZoom(1)}
              >
                {Math.round(scale * 100)}%
              </Button>
            </Tooltip>
            <IconButton
              label="Zoom in"
              size="icon-compact"
              disabled={larger === scale}
              onClick={() => setManualZoom(larger)}
            >
              <ZoomIn />
            </IconButton>
            <Button
              variant="ghost"
              size="compact"
              aria-pressed={manualZoom === null}
              onClick={() => setManualZoom(null)}
            >
              Fit
            </Button>
          </ViewBarGroup>
          <ViewBarGroup>
            <Tooltip content="Find in page">
              <Button
                ref={findTrigger}
                data-html-find-trigger=""
                variant="ghost"
                size="compact"
                aria-label="Find in page"
                aria-keyshortcuts="Meta+F Control+F"
                aria-pressed={finding}
                onClick={(event) => {
                  if (!closeFind()) openFind(event.currentTarget);
                }}
              >
                <Search aria-hidden="true" data-icon="inline-start" />
                <span>Find</span>
              </Button>
            </Tooltip>
            <IconButton
              label="Reload preview"
              size="icon-compact"
              onClick={() => selectPage(activePath)}
            >
              <RotateCw aria-hidden="true" />
            </IconButton>
          </ViewBarGroup>
        </ViewBar>
      </div>
    </div>
  );
}
