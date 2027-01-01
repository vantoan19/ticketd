/**
 * The comment boxes that are open. A Send, from wherever it starts, takes what they hold
 * and closes the ones whose comment it took, so nothing can be sent a second time.
 */
type OpenBoxHandle = {
  artifactId: string;
  /** Writes what is typed; false where that did not work. */
  keep: () => Promise<boolean>;
  /** A Send left with these comments. */
  left: (discussionIds: readonly string[]) => void;
};

const boxes = new Set<OpenBoxHandle>();

const on = (artifactId: string) =>
  [...boxes].filter((box) => box.artifactId === artifactId);

export function registerBox(box: OpenBoxHandle) {
  boxes.add(box);
  return () => {
    boxes.delete(box);
  };
}

export const keepOpenBoxes = async (artifactId: string) =>
  (await Promise.all(on(artifactId).map((box) => box.keep()))).every(Boolean);

export const leftWith = (
  artifactId: string,
  discussionIds: readonly string[],
) => {
  for (const box of on(artifactId)) box.left(discussionIds);
};
