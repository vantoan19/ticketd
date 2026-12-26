/** A drawn waveform: the same for every audio Artifact, not a reading of its sound. */
export const WAVE = Array.from(
  { length: 44 },
  (_, bar) =>
    `${12 + Math.abs(70 * Math.sin(bar * 0.32) * Math.cos(bar * 0.97))}%`,
);
