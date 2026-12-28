import { fileType } from "@/features/attachments/file-words";
import type {
  ArtifactFile,
  ArtifactVersionSummary,
  ArtifactView,
} from "@/lib/api/artifacts";
import { primaryFile } from "../primary-file";

/** One side: which version, and which File in it by name. */
export type ComparisonSide = { version: string; name: string };

/** Only two pictures or two PDFs are put side by side. */
export function comparableKind(filename: string) {
  const { family } = fileType(filename);
  return family === "image" || family === "pdf" ? family : null;
}

/** The Files of a version that can stand beside one of this kind. */
export const sameKind = (files: ArtifactFile[], filename: string) =>
  files.filter(
    (file) => comparableKind(file.filename) === comparableKind(filename),
  );

/**
 * The File on screen that a comparison would start from. A Design as a whole is
 * never compared; a File opened inside it is.
 */
export const comparedFile = (
  view: ArtifactView,
  member: ArtifactFile | undefined,
) =>
  member ?? (view.artifact_type === "design" ? undefined : primaryFile(view));

/**
 * The two sides a comparison opens with, the older version first. Null when the
 * shown File is not a picture or a PDF, or has nothing to stand beside.
 */
export function comparisonStart(
  view: Pick<ArtifactView, "version_id" | "number" | "files">,
  shown: ArtifactFile | undefined,
  versions: ArtifactVersionSummary[],
): [ComparisonSide, ComparisonSide] | null {
  if (!shown || !comparableKind(shown.filename)) return null;
  const read = { version: view.version_id, name: shown.name };
  const others = versions
    .filter((each) => !each.removed && each.id !== view.version_id)
    .sort((a, b) => b.number - a.number);
  const older = others.find((each) => each.number <= view.number);
  if (older) return [{ version: older.id, name: shown.name }, read];
  const newer = others.at(-1);
  if (newer) return [read, { version: newer.id, name: shown.name }];
  const beside = sameKind(view.files, shown.filename).find(
    (file) => file.name !== shown.name,
  );
  return beside
    ? [{ version: view.version_id, name: beside.name }, read]
    : null;
}
