/** The player of an audio or video Artifact, where a moment of it is commented on. */
import { useMemo, useSyncExternalStore, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { scrubTo } from "@/features/discussions/media-player";
import { formatTime, type TimeSpan } from "@/features/discussions/media-time";
import { CirclePause, MessageSquarePlus, Play } from "@/lib/icons";
import { WAVE } from "./wave";
import "./player.css";

/** How much of a recording one press marks. */
const RANGE_MS = 3000;

const EVENTS = [
  "loadedmetadata",
  "durationchange",
  "timeupdate",
  "seeked",
  "play",
  "pause",
  "emptied",
];

const NOTHING = { now: 0, length: 0, paused: true };

/**
 * What the recording last reported. Its clock runs between any two looks while it
 * plays, so it is read when something happened, never while drawing.
 */
function readings(media: HTMLMediaElement | null) {
  const read = () =>
    media
      ? {
          now: media.currentTime,
          length: Number.isFinite(media.duration) ? media.duration : 0,
          paused: media.paused,
        }
      : NOTHING;
  let last = read();
  const heard = new Set<() => void>();
  const look = () => {
    last = read();
    for (const changed of heard) changed();
  };
  return {
    look,
    last: () => last,
    subscribe: (changed: () => void) => {
      if (heard.size === 0)
        for (const event of EVENTS) media?.addEventListener(event, look);
      heard.add(changed);
      last = read();
      return () => {
        heard.delete(changed);
        if (heard.size === 0)
          for (const event of EVENTS) media?.removeEventListener(event, look);
      };
    },
  };
}

const at = (ms: number) => formatTime({ start_ms: ms, end_ms: null });

export function ArtifactPlayer({
  media,
  audio,
  onMark,
  children,
}: {
  media: HTMLMediaElement | null;
  audio: boolean;
  onMark: (span: TimeSpan) => void;
  /** The audio or video element, without the browser's controls. */
  children: ReactNode;
}) {
  const player = useMemo(() => readings(media), [media]);
  const { now, length, paused } = useSyncExternalStore(
    player.subscribe,
    player.last,
  );

  const toggle = () => {
    if (!media) return;
    if (media.paused) void media.play()?.catch(() => {});
    else media.pause();
  };
  const mark = () => {
    if (!media) return;
    media.pause();
    const here = Math.round(media.currentTime * 1000);
    if (!audio) return onMark({ start_ms: here, end_ms: null });
    const last = Math.round(length * 1000);
    const start_ms = Math.max(0, Math.min(here, last - RANGE_MS));
    onMark({ start_ms, end_ms: Math.min(last, start_ms + RANGE_MS) });
  };

  return (
    <div className="artifact-player" data-audio={audio || undefined}>
      {audio ? (
        // Drawn, not a reading of the sound; the line below is where it plays.
        <div className="artifact-player-wave" aria-hidden="true">
          {WAVE.map((height, bar) => (
            <i key={bar} style={{ height }} />
          ))}
          <span style={{ width: `${length ? (now / length) * 100 : 0}%` }} />
        </div>
      ) : (
        // The button below plays it too.
        <div className="artifact-player-film" onClick={toggle}>
          {children}
        </div>
      )}
      {audio && children}
      <input
        type="range"
        aria-label="Seek"
        aria-valuetext={`${at(now * 1000)} of ${at(length * 1000)}`}
        min={0}
        max={length}
        step="any"
        value={now}
        disabled={!length}
        onChange={(event) => {
          if (media) scrubTo(media, Number(event.target.value));
          // The line follows a key press before the player says it has moved.
          player.look();
        }}
      />
      <div className="artifact-player-row">
        <IconButton
          label={paused ? "Play" : "Pause"}
          size="icon-control"
          disabled={!length}
          onClick={toggle}
        >
          {paused ? <Play /> : <CirclePause />}
        </IconButton>
        <span className="artifact-player-time">
          {at(now * 1000)} / {at(length * 1000)}
        </span>
        <Button
          type="button"
          variant="ghost"
          size="control"
          disabled={!length}
          onClick={mark}
        >
          <MessageSquarePlus />
          {audio ? "Mark 3 seconds" : "Comment here"}
        </Button>
      </div>
    </div>
  );
}
