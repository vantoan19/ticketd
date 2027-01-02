import type { StepPicture, TranscriptItem } from "./client";

export type StepScreenshot = {
  picture: StepPicture;
  step: string;
  owner: string | null;
  name: string;
  startedAt: string | null;
};

export function stepScreenshots(items: readonly TranscriptItem[]) {
  const entries = new Map<string, StepScreenshot>();
  for (const item of items) {
    if (item.kind !== "steps") continue;
    for (const [index, step] of item.steps.entries()) {
      for (const picture of step.pictures ?? []) {
        if (picture.kind !== "screenshot" || entries.has(picture.id)) continue;
        entries.set(picture.id, {
          picture,
          step: `${item.id}:${index}`,
          owner: item.owner ?? null,
          name: step.target || "Screenshot",
          startedAt: step.started_at ?? null,
        });
      }
    }
  }
  return Array.from(entries.values());
}
