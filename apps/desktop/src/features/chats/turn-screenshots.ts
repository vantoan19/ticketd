import type { StepPicture, TranscriptItem } from "./client";
import { appliedFileStep, changedPaths, isTestPath } from "./turn-checks";

function samePage(before: StepPicture, after: StepPicture) {
  const first = before.capture;
  const last = after.capture;
  return Boolean(
    first?.page_id &&
    first.page_id === last?.page_id &&
    first.theme &&
    first.theme === last.theme &&
    first.viewport &&
    first.viewport.width === last.viewport?.width &&
    first.viewport.height === last.viewport.height,
  );
}

const wasSeen = ({ picture }: { picture: StepPicture }) =>
  Boolean(picture.width && picture.height);

/** Use observed Steps before transcript grouping, independently of preview lifetime. */
export function turnScreenshots(items: readonly TranscriptItem[]) {
  const looks = new Map<string, { picture: StepPicture; order: number }>();
  const changes = new Map<string, number>();
  let firstEdit = Infinity;
  let order = 0;
  for (const item of items) {
    if (item.kind !== "steps") continue;
    for (const step of item.steps) {
      order += 1;
      if (appliedFileStep(step)) firstEdit = Math.min(firstEdit, order);
      for (const path of changedPaths(step)) {
        if (!isTestPath(path)) changes.set(path, order);
      }
      if ((step.state ?? "done") !== "done") continue;
      for (const picture of step.pictures ?? []) {
        if (picture.kind !== "screenshot" || looks.has(picture.id)) continue;
        looks.set(picture.id, { picture, order });
      }
    }
  }
  const attempts = [...looks.values()];
  const observed = attempts.filter(wasSeen);
  const last = observed.at(-1);
  if (!last) return undefined;
  // An unverified later attempt cannot establish that the earlier look is the After view.
  const before =
    last === attempts.at(-1) && last.order > firstEdit
      ? observed
          .filter(
            ({ picture, order }) =>
              order < firstEdit && samePage(picture, last.picture),
          )
          .at(-1)?.picture
      : undefined;
  return {
    pictures: observed.map(({ picture }) => picture),
    before,
    after: last.picture,
    changedSince: [...changes.values()].filter((order) => order > last.order)
      .length,
  };
}
