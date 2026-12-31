import {
  useCallback,
  useEffect,
  useEffectEvent,
  useId,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
  type Ref,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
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
  type HtmlPreviewArchiveFallback,
  type HtmlPreviewSession,
} from "@/lib/api/attachments";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { HtmlPagePicker } from "./HtmlPagePicker";
import { PreviewLoading } from "./PreviewState";
import { ViewBar, ViewBarGroup } from "./ViewBar";
import {
  useHtmlPreviewBridge,
  type HtmlPlace,
  type HtmlPreviewFindResult,
  type HtmlPreviewMetrics,
} from "./html-preview-bridge";
import {
  keepPreviewAlive,
  previewPageBase,
  previewPageUrl,
} from "./html-preview-session";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import { stepZoom } from "./pdf-layout";

// Wait for the local response and first layout, without waiting on authored assets.
const HTML_RESPONSE_TIMEOUT = 45_000;
// A completed frame load without its bridge usually means the page was unavailable.
const HTML_BRIDGE_TIMEOUT = 1_500;
const FIT_REMEASURE_INTERVAL = 250;
const PAGE_INSET = 16;

export type HtmlStageCommands = {
  openFind: () => void;
  handleEscape: () => boolean;
  captureReadingPosition: () => Promise<void> | undefined;
  restoreReadingPosition: () => void;
};

/** The iframe reveals its own text. The outer viewport may still clip the scaled page. */
function revealFindResult(
  result: HtmlPreviewFindResult,
  frame: HTMLIFrameElement,
  viewport: HTMLDivElement,
  scale: number,
  pageInset: number,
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
  const inset = pageInset * viewportScale;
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

export type HtmlPagePlace = HtmlPlace & { page: string };

/** What a discussion asks of the report: pick a place in it, or outline one. */
export type HtmlPlacing = {
  picking: boolean;
  /** A new object outlines it again. */
  show: {
    page: string;
    selector: string;
    quote: string;
    steps?: HtmlPagePlace["steps"];
  } | null;
  onPicked: (place: HtmlPagePlace) => void;
  onPickEnded: (reason: "cancelled" | "unavailable") => void;
  /** `restored` is false when the earlier state of the page could not be put back. */
  onShown: (found: boolean, restored?: boolean) => void;
};

type ReportProps = {
  workspace: string;
  file: Attachment;
  onRetry: () => void;
  onEscape?: (() => void) | undefined;
  onBundlePages?: ((locator: string, pages: number) => void) | undefined;
  onArchiveFallback?: (fallback: HtmlPreviewArchiveFallback) => void;
  commands?: Ref<HtmlStageCommands> | undefined;
  placing?: HtmlPlacing | undefined;
  /** The room left around the page; a viewer that shows it edge to edge gives none. */
  inset?: number | undefined;
};

type RequestedPage = { revision: number; path: string };

type ExternalLinkRequest = {
  token: string;
  url: string;
  lifetime: AbortController;
};

/** A live HTML report, served from its own loopback origin. */
export function HtmlStage({
  attempt,
  ...props
}: ReportProps & { attempt: number }) {
  return (
    <HtmlReport
      key={`${props.workspace}/${props.file.id}/${props.file.locator}/${attempt}`}
      {...props}
    />
  );
}

function HtmlReport({
  workspace,
  file,
  onRetry,
  onEscape,
  onBundlePages,
  onArchiveFallback,
  commands,
  placing,
  inset = PAGE_INSET,
}: ReportProps) {
  const frame = useRef<HTMLIFrameElement>(null);
  const viewport = useRef<HTMLDivElement>(null);
  const [boundary, setBoundary] = useState<HTMLDivElement | null>(null);
  const [request, setRequest] = useState({
    path: null as string | null,
    revision: 0,
    sessionRevision: 0,
  });
  const { sessionRevision } = request;
  const [opened, setOpened] = useState<{
    revision: number;
    session: HtmlPreviewSession;
  } | null>(null);
  const [openFailure, setOpenFailure] = useState<{
    revision: number;
    failure: FailureDescription;
  } | null>(null);
  const recordPages = useEffectEvent((pages: number) => {
    if (pages) onBundlePages?.(file.locator, pages);
  });
  const showArchiveFallback = useEffectEvent(
    (fallback: HtmlPreviewArchiveFallback) => {
      onArchiveFallback?.(fallback);
    },
  );
  useEffect(() => {
    let active = true;
    let session: HtmlPreviewSession | undefined;
    const close = (token: string) => {
      // The desktop also expires abandoned sessions.
      void attachments.closeHtmlPreview(token).catch(() => {});
    };
    attachments.openHtmlPreview(workspace, file.id).then(
      (result) => {
        if ("archive_status" in result) {
          if (active) showArchiveFallback(result);
        } else if (active) {
          session = result;
          setOpened({ revision: sessionRevision, session });
          recordPages(result.pages.length);
        } else {
          close(result.token);
        }
      },
      (reason: unknown) => {
        if (active)
          setOpenFailure({
            revision: sessionRevision,
            failure: describeFailure(reason, "read the report"),
          });
      },
    );
    return () => {
      active = false;
      if (session) close(session.token);
    };
  }, [workspace, file.id, sessionRevision]);

  const session = opened?.revision === sessionRevision ? opened.session : null;
  const manifest = opened?.session;
  const keepToken = session?.token;
  // A preview the desktop ended is opened again, at the same page.
  const reopen = useEffectEvent(() => renewPage());
  const kept = useRef<ReturnType<typeof keepPreviewAlive>>(undefined);
  useEffect(() => {
    if (!keepToken) return;
    kept.current = keepPreviewAlive(keepToken, () => reopen());
    return kept.current;
  }, [keepToken]);
  // A removed File ends its preview, so ask as soon as anything changed.
  useOnWorkspaceChange(() => kept.current?.check());
  const start = manifest
    ? decodeURIComponent(
        new URL(manifest.url).pathname.slice(previewPageBase(manifest).length),
      )
    : "";
  const [location, setLocation] = useState<
    | (RequestedPage & { status: "ready"; documentId: string })
    | (RequestedPage & { status: "unavailable" })
    | null
  >(null);
  const currentLocation =
    location?.revision === request.revision ? location : null;
  const ready = currentLocation?.status === "ready";
  const [fittedDocument, setFittedDocument] = useState<string | null>(null);
  const readyDocument = ready ? currentLocation.documentId : null;
  const fitted = readyDocument !== null && readyDocument === fittedDocument;
  const [reportCanvas, setReportCanvas] =
    useState<HtmlPreviewMetrics["canvas"]>();
  const canvasColor =
    ready && reportCanvas?.documentId === currentLocation.documentId
      ? reportCanvas.color
      : undefined;
  const [frameLoad, setFrameLoad] = useState<RequestedPage | null>(null);
  const unconfirmedLoad =
    frameLoad?.revision === request.revision ? frameLoad : null;
  const navigationHint = useRef<(RequestedPage & { at: number }) | null>(null);
  const [timeout, setTimeoutPage] = useState<RequestedPage | null>(null);
  const timedOut = timeout?.revision === request.revision ? timeout : null;
  const activePath =
    timedOut?.path ?? currentLocation?.path ?? request.path ?? start;
  const leaseFailure =
    openFailure?.revision === sessionRevision ? openFailure.failure : null;
  const failed =
    Boolean(leaseFailure) ||
    Boolean(timedOut) ||
    currentLocation?.status === "unavailable";
  const [externalLink, setExternalLink] = useState<ExternalLinkRequest | null>(
    null,
  );
  const externalLinkTitle = useId();
  const cancelLinkButton = useRef<HTMLButtonElement>(null);
  const linkWasShown = useRef(false);
  useLayoutEffect(() => {
    if (externalLink) {
      linkWasShown.current = true;
      cancelLinkButton.current?.focus({ preventScroll: true });
      return () => externalLink.lifetime.abort();
    }
    if (!linkWasShown.current) return;
    linkWasShown.current = false;
    if (document.activeElement === document.body)
      (frame.current ?? viewport.current)?.focus({ preventScroll: true });
  }, [externalLink]);

  const [finding, setFinding] = useState(false);
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<HtmlPreviewFindResult | null>(null);
  useEffect(() => {
    if (!session || failed || (fitted && !unconfirmedLoad)) return;
    const timer = window.setTimeout(
      () => {
        setExternalLink(null);
        setTimeoutPage({
          revision: request.revision,
          path: unconfirmedLoad?.path ?? activePath,
        });
        setMatches(null);
      },
      unconfirmedLoad ? HTML_BRIDGE_TIMEOUT : HTML_RESPONSE_TIMEOUT,
    );
    return () => window.clearTimeout(timer);
  }, [activePath, fitted, failed, unconfirmedLoad, request.revision, session]);

  const lastWidth = useRef<{
    viewport: number;
    overflow: number;
    responsiveOverflow: number;
    triedBreakpoint: boolean;
    shrinkRevision: number;
    fromNaturalWidthProbe: boolean;
    fit:
      | {
          viewport: number;
          boxes: number;
          fitsConstrainedWidth: boolean;
        }
      | undefined;
  } | null>(null);
  const lastRemeasure = useRef(-Infinity);
  const followedUpAfterProbe = useRef(false);
  const [available, setAvailable] = useState({ width: 0, height: 0 });
  const [boardWidth, setBoardWidth] = useState<number | null>(null);
  const [remeasurePending, setRemeasurePending] = useState(false);
  const [measuringNaturalWidth, setMeasuringNaturalWidth] = useState(false);
  const [manualZoom, setManualZoom] = useState<number | null>(null);
  const startRemeasure = useCallback(() => {
    lastRemeasure.current = performance.now();
    setRemeasurePending(false);
    setMeasuringNaturalWidth(true);
  }, []);
  useEffect(() => {
    if (!measuringNaturalWidth) return;
    const timer = window.setTimeout(
      () => setMeasuringNaturalWidth(false),
      HTML_BRIDGE_TIMEOUT,
    );
    return () => window.clearTimeout(timer);
  }, [measuringNaturalWidth]);
  const hasManifest = manifest !== undefined;
  useLayoutEffect(() => {
    const element = viewport.current;
    if (!element) return;
    const measure = () => {
      const width = Math.max(0, element.clientWidth - 2 * inset);
      const height = Math.max(0, element.clientHeight - 2 * inset);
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
  }, [inset]);
  const renderWidth = Math.max(available.width, boardWidth ?? 0);
  const canRemeasure =
    ready && !failed && available.width > 0 && renderWidth > available.width;
  useEffect(() => {
    if (!remeasurePending || !canRemeasure || measuringNaturalWidth) return;
    const remaining = Math.max(
      0,
      FIT_REMEASURE_INTERVAL - (performance.now() - lastRemeasure.current),
    );
    const timer = window.setTimeout(startRemeasure, remaining);
    return () => window.clearTimeout(timer);
  }, [remeasurePending, canRemeasure, measuringNaturalWidth, startRemeasure]);
  const frameWidth = measuringNaturalWidth ? available.width : renderWidth;
  const fit =
    available.width > 0 ? Math.min(1, available.width / renderWidth) : 1;
  const scale = manualZoom ?? fit;
  const smaller = stepZoom(scale, -1);
  const larger = stepZoom(scale, 1);
  const { show } = useStatusLine();
  const findInput = useRef<HTMLInputElement>(null);
  const findTrigger = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef<HTMLElement | null>(null);
  const bridge = useHtmlPreviewBridge(session, frame, {
    observeCanvas: ready && !failed && !externalLink,
    onEscape: () => {
      if (!handleEscape()) onEscape?.();
    },
    onOpenFind: () => openFind(frame.current),
    onFindResult: (result) => {
      if (!finding || !query) return;
      setMatches(result);
      if (frame.current && viewport.current)
        revealFindResult(result, frame.current, viewport.current, scale, inset);
    },
    onMetrics: ({
      width,
      viewportWidth,
      clientWidth,
      shrinkRevision,
      rightEdgeBoxes,
      fitsConstrainedWidth,
      canvas,
    }) => {
      if (canvas)
        setReportCanvas((previous) =>
          previous?.documentId === canvas.documentId &&
          previous.color === canvas.color
            ? previous
            : canvas,
        );
      if (frameWidth && viewportWidth !== frameWidth) return;
      const previous = lastWidth.current;
      const overflow = Math.max(0, width - clientWidth);
      if (measuringNaturalWidth) {
        // The zoom stays put while this one measurement tests the available width.
        setMeasuringNaturalWidth(false);
        setBoardWidth(overflow ? viewportWidth + overflow : null);
        lastWidth.current = {
          viewport: viewportWidth,
          overflow,
          responsiveOverflow: 0,
          triedBreakpoint: false,
          shrinkRevision,
          fromNaturalWidthProbe: true,
          fit: previous?.fit,
        };
        return;
      }
      if (overflow > 0) setRemeasurePending(false);
      let responsiveOverflow = 0;
      let triedBreakpoint =
        overflow > 0 && (previous?.triedBreakpoint ?? false);
      if (
        previous?.viewport === viewportWidth &&
        overflow >= previous.responsiveOverflow
      )
        responsiveOverflow = previous.responsiveOverflow;
      // Constant overflow follows the viewport. Changing overflow can come
      // from a media query breakpoint, so allow one more widening to settle.
      if (
        previous &&
        previous.viewport < viewportWidth &&
        previous.overflow > 0 &&
        overflow >= previous.overflow
      ) {
        if (overflow === previous.overflow || triedBreakpoint)
          responsiveOverflow = overflow;
        else triedBreakpoint = true;
      }
      const restoring = previous?.fromNaturalWidthProbe ?? false;
      const previousFit = previous?.fit;
      const comparableFit = previousFit?.viewport === viewportWidth;
      const continuingFit = restoring && comparableFit;
      const shrank =
        comparableFit &&
        ((rightEdgeBoxes !== undefined && rightEdgeBoxes < previousFit.boxes) ||
          (fitsConstrainedWidth && !previousFit.fitsConstrainedWidth));
      const fitSample =
        rightEdgeBoxes !== undefined
          ? {
              viewport: viewportWidth,
              boxes: continuingFit
                ? Math.min(previousFit.boxes, rightEdgeBoxes)
                : rightEdgeBoxes,
              fitsConstrainedWidth: Boolean(
                fitsConstrainedWidth ||
                (continuingFit && previousFit.fitsConstrainedWidth),
              ),
            }
          : previousFit;
      lastWidth.current = {
        viewport: viewportWidth,
        overflow,
        responsiveOverflow,
        triedBreakpoint,
        shrinkRevision,
        fromNaturalWidthProbe: false,
        fit: fitSample,
      };
      if (
        canRemeasure &&
        overflow === 0 &&
        previous &&
        (!restoring || !followedUpAfterProbe.current || shrank) &&
        previous.shrinkRevision !== shrinkRevision
      ) {
        // One follow-up catches changes during restoration. Further probes
        // require evidence of narrower layout so resize-only mutations settle.
        followedUpAfterProbe.current = restoring;
        if (performance.now() - lastRemeasure.current >= FIT_REMEASURE_INTERVAL)
          startRemeasure();
        else setRemeasurePending(true);
      }
      if (overflow > responsiveOverflow) {
        // Document scrollWidth excludes a classic vertical scrollbar. The
        // iframe needs enough room for the board and the scrollbar together.
        setBoardWidth(Math.max(boardWidth ?? 0, viewportWidth + overflow));
      } else if (ready) {
        setFittedDocument(currentLocation.documentId);
      }
    },
    onLocation: showPage,
    onLocationConfirmed: (path, documentId) => {
      setFrameLoad(null);
      showPage(path ?? activePath, documentId, true);
    },
    onNavigate: noteNavigation,
    onPlacePicked: (place) => placing?.onPicked({ page: activePath, ...place }),
    onPlaceCancelled: () => placing?.onPickEnded("cancelled"),
    onPlaceUnavailable: () => placing?.onPickEnded("unavailable"),
    onPlaceShown: (found, restored) => placing?.onShown(found, restored),
    onPageFailure: (path) => {
      dismissExternalLink();
      setMatches(null);
      setLocation({ revision: request.revision, path, status: "unavailable" });
    },
    onRequestExternalLink: (url) => {
      if (!session || failed || externalLink) return;
      const link = {
        token: session.token,
        url,
        lifetime: new AbortController(),
      };
      setExternalLink((current) => current ?? link);
    },
  });
  const picking = placing?.picking ?? false;
  const pickInReport = useEffectEvent((start: boolean) => {
    if (start) bridge.pickPlace();
    else bridge.stopPlace();
  });
  useEffect(() => {
    if (!picking || !readyDocument || failed) return;
    pickInReport(true);
    return () => pickInReport(false);
  }, [picking, readyDocument, failed]);

  const { measureLayout } = bridge;
  useLayoutEffect(() => {
    if (measuringNaturalWidth || (readyDocument && !fitted))
      measureLayout(frame.current?.contentWindow);
  }, [fitted, frameWidth, measureLayout, measuringNaturalWidth, readyDocument]);

  function dismissExternalLink() {
    // Consume the decision immediately, before React removes the controls.
    externalLink?.lifetime.abort();
    setExternalLink(null);
    return externalLink !== null;
  }

  function openExternalLink(button: HTMLButtonElement) {
    if (
      !externalLink ||
      externalLink.lifetime.signal.aborted ||
      externalLink.token !== session?.token ||
      button.closest("[inert]")
    )
      return;
    dismissExternalLink();
    void attachments
      .openHtmlPreviewLink(externalLink.token, externalLink.url)
      .catch((reason: unknown) => {
        show({
          tone: "error",
          message:
            toFailure(reason).kind === "rate_limited"
              ? "Wait a moment, then follow the preview link again."
              : "Couldn't open the preview link.",
        });
      });
  }

  function noteNavigation(path: string) {
    dismissExternalLink();
    navigationHint.current = {
      revision: request.revision,
      path,
      at: performance.now(),
    };
  }

  function showPage(path: string, documentId: string, loaded = false) {
    const changed =
      path !== activePath ||
      (currentLocation?.status === "ready" &&
        currentLocation.documentId !== documentId);
    if (changed) {
      dismissExternalLink();
      resetPageWidth();
      setMatches(null);
    }
    setLocation({
      revision: request.revision,
      path,
      status: "ready",
      documentId,
    });
    if (finding && query) {
      if (loaded && !changed) bridge.refreshFind(query);
      else if (changed || !matches?.total) bridge.find(query);
    }
  }

  function confirmFrameLoad() {
    dismissExternalLink();
    // WindowProxy identity survives ordinary links. A fresh reply confirms
    // that this load still has a bridge, even if the previous page was ready.
    const hint = navigationHint.current;
    navigationHint.current = null;
    const path =
      hint?.revision === request.revision &&
      performance.now() - hint.at < HTML_RESPONSE_TIMEOUT
        ? hint.path
        : activePath;
    setFrameLoad({ revision: request.revision, path });
    bridge.checkLocation();
  }

  function resetPageWidth() {
    setBoardWidth(null);
    setRemeasurePending(false);
    setMeasuringNaturalWidth(false);
    lastWidth.current = null;
    lastRemeasure.current = -Infinity;
    followedUpAfterProbe.current = false;
  }
  function selectPage(path: string, renewSession = false) {
    dismissExternalLink();
    if (path !== activePath || renewSession) resetPageWidth();
    setMatches(null);
    setFittedDocument(null);
    setRequest((previous) => ({
      path,
      revision: previous.revision + 1,
      sessionRevision: previous.sessionRevision + Number(renewSession),
    }));
  }
  function renewPage() {
    selectPage(activePath, true);
  }

  const wanted = placing?.show ?? null;
  const outlined = useRef<typeof wanted>(null);
  // The request whose page was loaded anew, so its steps are repeated from the start.
  const reloaded = useRef<typeof wanted>(null);
  const outline = useEffectEvent(() => {
    if (!wanted || outlined.current === wanted || !session) return;
    if (failed) {
      outlined.current = wanted;
      placing?.onShown(false);
    } else if (!readyDocument) {
      return;
    } else if (
      wanted.steps?.length &&
      reloaded.current !== wanted &&
      session.pages.includes(wanted.page)
    ) {
      reloaded.current = wanted;
      selectPage(wanted.page);
    } else if (wanted.page === activePath) {
      outlined.current = wanted;
      bridge.showPlace(wanted);
    } else if (session.pages.includes(wanted.page)) {
      selectPage(wanted.page);
    } else {
      outlined.current = wanted;
      placing?.onShown(false);
    }
  });
  useEffect(() => {
    // Outlining may turn the page, so it happens after this commit, not in it.
    const timer = window.setTimeout(outline, 0);
    return () => window.clearTimeout(timer);
  }, [wanted, readyDocument, failed]);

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
  function handleEscape() {
    return dismissExternalLink() || closeFind();
  }
  useImperativeHandle(commands, () => ({
    openFind: () => openFind(),
    handleEscape,
    captureReadingPosition: () =>
      readyDocument ? bridge.captureReadingPosition() : undefined,
    restoreReadingPosition: bridge.restoreReadingPosition,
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
  }, [finding, hasManifest]);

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
              <DesktopIcon name="Search" />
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
                  if (event.key !== "Enter" || event.nativeEvent.isComposing)
                    return;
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
              <DesktopIcon name="ChevronUp" />
            </IconButton>
            <IconButton
              label="Next match"
              size="icon-compact"
              disabled={!matches?.total}
              onClick={() => step(1)}
            >
              <DesktopIcon name="ChevronDown" />
            </IconButton>
            <IconButton
              label="Close find"
              size="icon-compact"
              onClick={closeFind}
            >
              <DesktopIcon name="X" />
            </IconButton>
          </div>
        </div>
      )}
      <div
        className={
          externalLink
            ? "attachment-report-viewport invisible"
            : "attachment-report-viewport"
        }
        inert={externalLink !== null || undefined}
        ref={viewport}
        data-page-failed={failed || undefined}
        role="region"
        aria-label="HTML page viewport"
        aria-busy={!failed && !fitted}
        tabIndex={0}
        style={{ padding: inset }}
      >
        {failed ? (
          <FailureState
            failure={
              leaseFailure ?? {
                code: "failed",
                title: `Couldn't load ${filename}`,
                sentence:
                  currentLocation?.status === "unavailable"
                    ? `The page could not be read. Folder ${folder}.`
                    : `The preview did not respond. Folder ${folder}.`,
                action: "retry",
                details: activePath,
              }
            }
            onRetry={manifest ? renewPage : onRetry}
          />
        ) : (
          <>
            {session && (
              <div
                className="attachment-report-page"
                style={{
                  width: renderWidth > 0 ? renderWidth * scale : undefined,
                  height:
                    available.height > 0 ? available.height * scale : undefined,
                  backgroundColor: canvasColor,
                  position: fitted ? undefined : "absolute",
                  visibility: fitted ? undefined : "hidden",
                }}
              >
                <iframe
                  ref={frame}
                  key={request.revision}
                  className="attachment-report-frame"
                  aria-label={`Report: ${file.display_name}`}
                  sandbox="allow-scripts allow-same-origin allow-forms allow-modals"
                  referrerPolicy="no-referrer"
                  src={
                    request.path === null
                      ? session.url
                      : previewPageUrl(session, request.path)
                  }
                  onLoad={confirmFrameLoad}
                  style={{
                    width: frameWidth || undefined,
                    height: available.height || undefined,
                    transform: `scale(${scale})`,
                    // A genuine viewport resize also exercises authored media queries.
                    // Keep its temporary layout out of the fitted page.
                    opacity: measuringNaturalWidth ? 0 : undefined,
                  }}
                />
              </div>
            )}
            {!fitted && <PreviewLoading />}
          </>
        )}
      </div>
      {externalLink && (
        <section
          aria-labelledby={externalLinkTitle}
          className="col-start-1 row-start-2 flex overflow-auto p-4"
          onKeyDown={(event) => {
            if (event.defaultPrevented) return;
            event.stopPropagation();
            if (event.key === "Escape") {
              event.preventDefault();
              dismissExternalLink();
            } else if (
              event.repeat &&
              (event.key === "Enter" || event.key === " ")
            ) {
              event.preventDefault();
            }
          }}
        >
          <div className="m-auto flex w-full max-w-md min-w-0 flex-col gap-4 rounded-(--radius-panel) bg-(--surface) p-4 sm:p-6">
            <h3
              id={externalLinkTitle}
              className="text-(length:--text-title) leading-(--text-title-line) font-medium"
            >
              Open external link?
            </h3>
            <p
              dir="ltr"
              tabIndex={0}
              className="max-h-56 overflow-auto rounded-(--radius-card) bg-(--recessed) px-3 py-2 font-mono text-(length:--text-code) wrap-anywhere select-text"
            >
              {externalLink.url}
            </p>
            <div className="flex flex-wrap justify-end gap-2">
              <Button
                ref={cancelLinkButton}
                type="button"
                variant="ghost"
                size="sm"
                onClick={dismissExternalLink}
              >
                Cancel
              </Button>
              <Button
                type="button"
                size="sm"
                onClick={(event) => openExternalLink(event.currentTarget)}
              >
                Open link
              </Button>
            </div>
          </div>
        </section>
      )}
      <div
        className="attachment-report-dock"
        style={{ visibility: manifest ? undefined : "hidden" }}
      >
        <ViewBar label="View">
          <OverlayBoundary element={boundary}>
            {manifest && (
              <HtmlPagePicker
                pages={manifest.pages}
                start={start}
                current={activePath}
                onSelect={selectPage}
              />
            )}
          </OverlayBoundary>
          <ViewBarGroup label="Zoom">
            <IconButton
              label="Zoom out"
              size="icon-compact"
              disabled={smaller === scale}
              onClick={() => setManualZoom(smaller)}
            >
              <DesktopIcon name="ZoomOut" />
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
              <DesktopIcon name="ZoomIn" />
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
            <Tooltip
              content="Find in page"
              shortcut={shortcutLabel("attachments-html-find")}
            >
              <Button
                ref={findTrigger}
                data-html-find-trigger=""
                variant="ghost"
                size="compact"
                aria-label="Find in page"
                aria-keyshortcuts={ariaKeyShortcuts("attachments-html-find")}
                aria-pressed={finding}
                onClick={(event) => {
                  if (!closeFind()) openFind(event.currentTarget);
                }}
              >
                <DesktopIcon name="Search" data-icon="inline-start" />
                <span>Find</span>
              </Button>
            </Tooltip>
            <IconButton
              label="Reload preview"
              size="icon-compact"
              onClick={renewPage}
            >
              <DesktopIcon name="RotateCw" />
            </IconButton>
          </ViewBarGroup>
        </ViewBar>
      </div>
    </div>
  );
}
