/** The played prototype, over the canvas, which stays as it was underneath. */
import { useEffect, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import { PlayFrame } from "../DesignFrame";
import type { Destination } from "../design-model";
import { useElementSize } from "../use-design";
import { useScreenPicture, type ScreenSource } from "./use-screen-picture";
import "./play.css";

/** The room around the page, and under it for the bar. */
const ROOM = { side: 48, under: 112 };

/** The screen as its picture, which has the page's shape. */
function Picture({
  picture,
  earlier,
  screen,
  unfinished,
}: {
  picture: ScreenSource | null;
  earlier: ScreenSource | undefined;
  screen: string;
  unfinished: boolean;
}) {
  const { url } = useScreenPicture(picture, screen, 800, earlier);
  return url ? (
    <img src={url} alt="" />
  ) : (
    unfinished && <span>Preview unavailable</span>
  );
}

export function PlayStage({
  session,
  picture,
  earlier,
  unfinished,
  destination,
  step,
  steps,
  command,
  onBack,
  onNext,
  onReached,
  onStop,
}: {
  session: HtmlPreviewSession | null;
  picture: ScreenSource | null;
  earlier: ScreenSource | undefined;
  unfinished: boolean;
  destination: Destination;
  /** Where this screen stands, from 0, and how many there are. */
  step: number;
  steps: number;
  command: number;
  onBack: () => void;
  onNext: () => void;
  onReached: (reached: { path: string; query: string; hash: string }) => void;
  onStop: () => void;
}) {
  const [root, setRoot] = useState<HTMLDivElement | null>(null);
  const size = useElementSize(root);
  const { width, height } = destination.screen;
  const scale = Math.max(
    0.1,
    Math.min(
      1,
      (size.width - ROOM.side) / width,
      (size.height - ROOM.under) / height,
    ),
  );
  // The arrow keys and Escape are Play's from the start.
  useEffect(() => {
    root?.focus({ preventScroll: true });
  }, [root]);
  const cover = (
    <Picture
      key={destination.id}
      picture={picture}
      earlier={earlier}
      unfinished={unfinished}
      screen={destination.id}
    />
  );
  return (
    <div
      ref={setRoot}
      className="design-play-stage"
      role="dialog"
      aria-label="Play"
      tabIndex={-1}
    >
      <div className="design-play-page">
        {size.width > 0 &&
          (session ? (
            <PlayFrame
              key={session.token}
              session={session}
              destination={destination}
              scale={scale}
              command={command}
              unfinished={unfinished}
              onReached={onReached}
              onEscape={onStop}
              cover={cover}
            />
          ) : (
            <span
              className="design-frame"
              style={{ width: width * scale, height: height * scale }}
            >
              <span className="design-play-cover">{cover}</span>
            </span>
          ))}
      </div>
      <div
        className="wb-float design-play-bar"
        role="toolbar"
        aria-label="Play"
      >
        <IconButton
          label="Screen before"
          size="icon-compact"
          disabled={steps < 2}
          onClick={onBack}
        >
          <DesktopIcon name="ArrowLeft" />
        </IconButton>
        <span className="design-play-at">
          <span className="design-play-title">{destination.title}</span>
          <small>
            {step + 1} of {steps}
          </small>
        </span>
        <IconButton
          label="Next screen"
          size="icon-compact"
          disabled={steps < 2}
          onClick={onNext}
        >
          <DesktopIcon name="ArrowRight" />
        </IconButton>
        <hr />
        <Button
          variant="ghost"
          size="compact"
          aria-label="Stop"
          onClick={onStop}
        >
          Stop <kbd aria-hidden="true">Esc</kbd>
        </Button>
      </div>
    </div>
  );
}
