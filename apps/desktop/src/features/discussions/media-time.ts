/** Moments and ranges in audio and video, as the File locator keeps them. */
export type TimeSpan = { start_ms: number; end_ms: number | null };

function clock(ms: number) {
  const seconds = Math.floor(ms / 1000);
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor(seconds / 60) % 60;
  const two = (value: number) => String(value).padStart(2, "0");
  return `${hours ? `${hours}:${two(minutes)}` : minutes}:${two(seconds % 60)}`;
}

export function formatTime({ start_ms, end_ms }: TimeSpan) {
  return end_ms === null
    ? clock(start_ms)
    : `${clock(start_ms)}–${clock(end_ms)}`;
}
