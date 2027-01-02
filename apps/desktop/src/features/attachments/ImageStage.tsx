import {
  use,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type RefObject,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import type { StageFile } from "./stage-source";
import { fitScale, type Size } from "./image-layout";
import { stepZoom } from "./pdf-layout";
import type { StageKeys } from "./PdfStage";
import { DockedViewBar } from "./docked-view-bar";
import { ViewBar, ViewBarGroup } from "./ViewBar";
import { FitValue } from "./FitValue";
import { useDragPan } from "./use-drag-pan";

/** Insets used by the picture canvas and by Fit, with room for the controls below. */
const FLOATING_INSET = { top: 28, side: 32, bottom: 76 };
/** With its bar in a footer of its own, the picture has the whole stage. */
const DOCKED_INSET = { top: 21, side: 24, bottom: 21 };
/** A docked viewer enlarges a small picture up to 155%, as it does a PDF page. */
const DOCKED_FIT_MAX = 1.55;

/**
 * A picture in the viewer: it fits inside the stage above the view bar on its own
 * checkerboard, and the stage stays recessed. The bar is the zoom group
 * ("- 66% + · Fit"); clicking the picture toggles Fit and 100%, and dragging
 * pans an overflowing picture. + - 0 zoom and fit while the stage has focus.
 */
export function ImageStage({
  controls,
  narrow = false,
  fitWidth = false,
  file,
  url,
  size,
  onError,
  onNaturalSize,
  scrollerRef,
  keysRef,
  overlay,
}: {
  controls?: React.ReactNode;
  narrow?: boolean;
  /** Reading-width fit for tall captures that scroll vertically. */
  fitWidth?: boolean;
  file: StageFile;
  url: string;
  /** The size the file's header states, so the picture has its place before it loads. */
  size?: Size | undefined;
  onError: () => void;
  /** The size of the loaded picture, when `size` did not already say it. */
  onNaturalSize?: (size: Size) => void;
  scrollerRef: RefObject<HTMLElement | null>;
  keysRef: StageKeys;
  /** Drawn over the picture, at its size. */
  overlay?: React.ReactNode;
}) {
  const docked = use(DockedViewBar) !== null;
  const inset = docked ? DOCKED_INSET : FLOATING_INSET;
  const sideInset = narrow ? 18 : inset.side;
  const image = useRef<HTMLImageElement>(null);
  const [loaded, setLoaded] = useState<Size | null>(null);
  const [room, setRoom] = useState<Size | null>(null);
  // The loaded picture has the last word: only a JPEG's header is read for how it is turned.
  // No size before the room is known: at its full size the picture would bring scrollbars,
  // which take some of the room being measured.
  const natural = room && (loaded ?? size ?? null);
  // The width the stage shows, which the bar spans so it stays centered while it scrolls.
  const [shown, setShown] = useState(0);
  const [zoom, setZoom] = useState<number | "fit">("fit");
  const { dragging, startPan, consumeDragClick } = useDragPan(scrollerRef);
  // The point of the picture in the middle of the view, kept across a zoom.
  const anchor = useRef<{ x: number; y: number } | null>(null);

  useEffect(() => {
    const picture = image.current;
    // Strict Mode rehearses cleanup/setup; restore the source it removed. Setting a
    // source that is already there would load the picture again.
    if (picture && picture.getAttribute("src") !== url)
      picture.setAttribute("src", url);
    return () => picture?.removeAttribute("src");
  }, [url]);

  // The space the picture has: the stage inside its own padding and the picture's.
  // Read before the first paint, so the picture is never drawn at another size first.
  // A stage that appears together with its picture is not in its ref yet on the first
  // pass; the second, still before the paint, finds it.
  const [passed, setPassed] = useState(false);
  useLayoutEffect(() => {
    const stage = scrollerRef.current;
    if (!stage) {
      setPassed(true);
      return;
    }
    const measure = () => {
      const style = getComputedStyle(stage);
      const padding = (side: "Left" | "Right" | "Top" | "Bottom") =>
        Number.parseFloat(style[`padding${side}`]) || 0;
      const visible = stage.clientWidth - padding("Left") - padding("Right");
      const width = visible - 2 * sideInset;
      const height =
        stage.clientHeight -
        padding("Top") -
        padding("Bottom") -
        inset.top -
        inset.bottom;
      setShown(visible);
      setRoom((room) =>
        room?.width === width && room.height === height
          ? room
          : { width, height },
      );
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(stage);
    return () => observer.disconnect();
  }, [scrollerRef, sideInset, inset, passed]);

  const fit =
    room && natural
      ? fitScale(
          natural,
          fitWidth ? { ...room, height: Infinity } : room,
          docked ? DOCKED_FIT_MAX : 1,
        )
      : 1;
  const scale = zoom === "fit" ? fit : zoom;

  function changeZoom(next: number | "fit") {
    const stage = scrollerRef.current;
    if (stage && (next === "fit" ? fit : next) !== scale) {
      anchor.current = {
        x: (stage.scrollLeft + stage.clientWidth / 2) / stage.scrollWidth,
        y: (stage.scrollTop + stage.clientHeight / 2) / stage.scrollHeight,
      };
    }
    setZoom(next);
  }
  useLayoutEffect(() => {
    const stage = scrollerRef.current;
    const point = anchor.current;
    if (!stage || !point) return;
    anchor.current = null;
    stage.scrollLeft = point.x * stage.scrollWidth - stage.clientWidth / 2;
    stage.scrollTop = point.y * stage.scrollHeight - stage.clientHeight / 2;
    // Only a new scale moves the view.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scale]);

  useEffect(() => {
    // The stage hands every key it hears to the format showing in it.
    keysRef.current = (event) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      if (
        event.target instanceof HTMLElement &&
        event.target.closest("input, textarea, select, [contenteditable]")
      )
        return;
      if (event.key === "+" || event.key === "=")
        changeZoom(stepZoom(scale, 1));
      else if (event.key === "-") changeZoom(stepZoom(scale, -1));
      else if (event.key === "0") changeZoom("fit");
      else return;
      event.preventDefault();
    };
    return () => {
      keysRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [keysRef, scale, fit]);

  const fitted = zoom === "fit";
  const pannable =
    room &&
    natural &&
    (Math.round(natural.width * scale) > room.width ||
      Math.round(natural.height * scale) > room.height);
  return (
    <>
      <div
        className="attachment-picture"
        style={
          {
            "--picture-top": `${inset.top}px`,
            "--picture-bottom": `${inset.bottom}px`,
            "--picture-side": sideInset + "px",
          } as CSSProperties
        }
      >
        <div className="attachment-picture-frame">
          <img
            ref={image}
            className="attachment-preview-image"
            src={url}
            alt={file.display_name}
            draggable={false}
            data-loading={loaded ? undefined : ""}
            data-unsized={natural ? undefined : ""}
            // A click toggles between the picture fitted and at its own size.
            data-zoom={fitted ? "in" : "out"}
            data-pannable={pannable ? "" : undefined}
            data-dragging={dragging ? "" : undefined}
            style={
              natural
                ? {
                    // Rounding up can push the proportional height past the stage.
                    width: fitted
                      ? natural.width * scale
                      : Math.round(natural.width * scale),
                    height: "auto",
                    aspectRatio: `${natural.width} / ${natural.height}`,
                  }
                : undefined
            }
            onLoad={(event) => {
              const { naturalWidth: width, naturalHeight: height } =
                event.currentTarget;
              if (width > 0 && height > 0) {
                setLoaded({ width, height });
                if (width !== size?.width || height !== size.height)
                  onNaturalSize?.({ width, height });
              }
            }}
            onPointerDown={startPan}
            onClick={() => {
              if (!consumeDragClick()) changeZoom(fitted ? 1 : "fit");
            }}
            onError={onError}
          />
          {overlay}
        </div>
      </div>
      <div
        className="attachment-picture-bar"
        style={
          shown
            ? ({ "--stage-width": `${shown}px` } as CSSProperties)
            : undefined
        }
      >
        <ViewBar label="View">
          <ViewBarGroup label="Zoom">
            <IconButton
              label="Zoom out"
              size="icon-compact"
              shortcut="-"
              onClick={() => changeZoom(stepZoom(scale, -1))}
            >
              <DesktopIcon name={docked ? "Minus" : "ZoomOut"} />
            </IconButton>
            {docked ? (
              <FitValue scale={scale} onFit={() => changeZoom("fit")} />
            ) : (
              <span className="view-bar-value">{Math.round(scale * 100)}%</span>
            )}
            <IconButton
              label="Zoom in"
              size="icon-compact"
              shortcut="+"
              onClick={() => changeZoom(stepZoom(scale, 1))}
            >
              <DesktopIcon name={docked ? "Plus" : "ZoomIn"} />
            </IconButton>
            {!docked && (
              <Button
                variant="ghost"
                size="compact"
                aria-pressed={fitted}
                onClick={() => changeZoom("fit")}
              >
                Fit
              </Button>
            )}
          </ViewBarGroup>
          {controls}
        </ViewBar>
      </div>
    </>
  );
}
