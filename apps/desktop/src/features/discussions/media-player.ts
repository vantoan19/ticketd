/** Reading the time of an audio or video player, and returning it to a pinned one. */
import type { ReactElement, ReactNode } from "react";
import type { TimeSpan } from "./media-time";

/** What the player on screen hands to the comments beside it. */
export type MediaPlacing = {
  onPlayer: (player: HTMLMediaElement | null) => void;
  /** Draws the controls in place of the browser's. */
  frame?:
    | ((
        element: ReactElement,
        player: HTMLMediaElement | null,
        audio: boolean,
      ) => ReactNode)
    | undefined;
};

export function currentMs(element: HTMLMediaElement) {
  return Math.round(element.currentTime * 1000);
}

/** Moves the player as the person drags its line. */
export function scrubTo(element: HTMLMediaElement, seconds: number) {
  element.currentTime = seconds;
}

/**
 * Pauses the player at the start of the span. False leaves it where it was, because
 * the File is shorter than the time, so nothing unrelated is shown in its place.
 */
export async function seekTo(element: HTMLMediaElement, span: TimeSpan) {
  if (element.readyState < HTMLMediaElement.HAVE_METADATA)
    await new Promise((resolve) =>
      element.addEventListener("loadedmetadata", resolve, { once: true }),
    );
  const seconds = span.start_ms / 1000;
  if (seconds > element.duration) return false;
  element.pause();
  element.currentTime = seconds;
  return true;
}
