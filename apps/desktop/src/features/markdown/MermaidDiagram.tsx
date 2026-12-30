import { useEffect, useId, useRef, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { CopySourceButton } from "./CopySourceButton";
import { CopyButton } from "@/components/ui/copy-button";
import { IconButton } from "@/components/ui/icon-button";
import { BlockHeader } from "./BlockHeader";
import { cachedDiagram, renderDiagram } from "./mermaid-renderer";
import { useDarkTheme } from "@/lib/preferences";

type Result = {
  source: string;
  dark: boolean;
  svg: string;
  error: string;
  detail?: string;
};

const SOURCE_DEBOUNCE_MS = 150;

export function MermaidDiagram({ source }: { source: string }) {
  const dark = useDarkTheme();
  const cached = cachedDiagram(source, dark);
  const [result, setResult] = useState<Result | null>(null);
  const [showSource, setShowSource] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [zoom, setZoom] = useState(100);
  const [attempt, setAttempt] = useState(0);
  const sourceId = useId();
  const mountedSourceRef = useRef<string | null>(null);
  useEffect(() => {
    if (cached !== null) {
      mountedSourceRef.current = source;
      return;
    }
    const isSourceUpdate =
      mountedSourceRef.current !== null && mountedSourceRef.current !== source;
    mountedSourceRef.current = source;
    let active = true;
    const start = () => {
      void renderDiagram(source, dark, () => active).then(
        (svg) => {
          if (active) setResult({ source, dark, svg, error: "" });
        },
        (reason: unknown) => {
          if (active)
            setResult({
              source,
              dark,
              svg: "",
              detail:
                reason instanceof Error ? reason.message : "Rendering failed.",
              error: `Could not render this diagram. ${reason instanceof Error && /limit|configuration|external resources/.test(reason.message) ? reason.message : "Check its source in the editor."}`,
            });
        },
      );
    };
    if (!isSourceUpdate) {
      start();
      return () => {
        active = false;
      };
    }
    const timer = setTimeout(start, SOURCE_DEBOUNCE_MS);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [source, dark, attempt, cached]);
  const current: Result | null =
    cached !== null
      ? { source, dark, svg: cached, error: "" }
      : result?.source === source && result.dark === dark
        ? result
        : null;
  const unpainted = !current || Boolean(current.error);
  // A window that was hidden while the diagram rendered paints it when shown again.
  useEffect(() => {
    if (!unpainted) return;
    const retry = () => {
      if (document.visibilityState !== "hidden") setAttempt((n) => n + 1);
    };
    window.addEventListener("focus", retry);
    document.addEventListener("visibilitychange", retry);
    return () => {
      window.removeEventListener("focus", retry);
      document.removeEventListener("visibilitychange", retry);
    };
  }, [unpainted]);
  const sourceVisible = showSource || Boolean(current?.error);
  const zoomControls = (
    <div className="markdown-block-toolbar">
      <span>Zoom</span>
      <Button
        type="button"
        variant="ghost"
        size="compact"
        aria-label="Zoom out"
        disabled={zoom <= 50}
        onClick={() => setZoom((value) => Math.max(50, value - 25))}
      >
        −
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="compact"
        aria-label="Reset zoom"
        onClick={() => setZoom(100)}
      >
        {zoom}%
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="compact"
        aria-label="Zoom in"
        disabled={zoom >= 300}
        onClick={() => setZoom((value) => Math.min(300, value + 25))}
      >
        +
      </Button>
    </div>
  );
  const diagram = current?.svg ? (
    <div
      className="mermaid-viewer"
      tabIndex={0}
      role="region"
      aria-label="Scrollable diagram"
    >
      <div
        className="mermaid-canvas"
        style={{ zoom: zoom / 100 }}
        role="img"
        aria-label="Mermaid diagram"
        dangerouslySetInnerHTML={{ __html: current.svg }}
      />
    </div>
  ) : null;
  return (
    <section
      className="mermaid-block"
      aria-label="Mermaid block"
      onClick={(event) => event.stopPropagation()}
      onDoubleClick={(event) => event.stopPropagation()}
    >
      <Dialog open={expanded} onOpenChange={setExpanded}>
        <BlockHeader label="Mermaid">
          <IconButton
            type="button"
            label="Source"
            aria-pressed={sourceVisible}
            aria-expanded={sourceVisible}
            aria-controls={sourceId}
            disabled={Boolean(current?.error)}
            onClick={() => setShowSource((value) => !value)}
          >
            <DesktopIcon name="Code" />
            <span className="mermaid-caption" aria-hidden="true">
              Source
            </span>
          </IconButton>
          <CopyButton label="Copy" iconCaption="Copy" text={source} />
          <DialogTrigger asChild>
            <IconButton type="button" label="Expand" disabled={!current?.svg}>
              <DesktopIcon name="Maximize2" />
            </IconButton>
          </DialogTrigger>
        </BlockHeader>
        {current?.error ? (
          <Alert tone="error" data-reason={current.detail}>
            <AlertDescription>{current.error}</AlertDescription>
          </Alert>
        ) : !current ? (
          // A block-sized skeleton: the diagram arrives in place without moving the text below.
          <div role="status" className="mermaid-pending">
            <Skeleton aria-hidden="true" className="h-full w-full" />
            <span className="sr-only">Rendering diagram…</span>
          </div>
        ) : !expanded ? (
          diagram
        ) : null}
        {sourceVisible && (
          <pre
            id={sourceId}
            className="mermaid-source"
            aria-label="Mermaid source"
            tabIndex={0}
          >
            {source}
          </pre>
        )}
        <DialogContent variant="flush" size="viewer" showCloseButton={false}>
          <div className="mermaid-expanded">
            <div
              data-slot="viewer-header"
              className="ui-pane-header mermaid-expanded-header"
            >
              <span className="ui-pane-header-title">
                <DialogTitle>Expanded Mermaid diagram</DialogTitle>
              </span>
              <span className="ui-pane-header-actions">
                {zoomControls}
                <span className="mermaid-header-divider" aria-hidden="true" />
                <CopySourceButton label="Copy source" icon source={source} />
                <DialogClose asChild>
                  <IconButton label="Close" shortcut="Esc">
                    <DesktopIcon name="X" />
                  </IconButton>
                </DialogClose>
              </span>
            </div>
            <DialogDescription className="sr-only">
              Scroll to explore the diagram, or adjust its zoom. Escape closes
              this view.
            </DialogDescription>
            {diagram}
          </div>
        </DialogContent>
      </Dialog>
    </section>
  );
}
