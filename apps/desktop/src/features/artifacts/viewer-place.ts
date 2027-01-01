import type { ArtifactFile } from "@/lib/api/artifacts";

/** A place inside one exact version, as a link names it. */
export type ViewerPlace =
  | { kind: "range"; sheet: string; range: string }
  | { kind: "slide"; number: number; id: number }
  /** All screens of a Design, not where it was left. */
  | { kind: "all" }
  /** A page of a Design. */
  | { kind: "page"; id: string }
  /** A Design screen or state; `flow` and `focus` when returning to a comment. */
  | { kind: "screen"; id: string; flow?: string; focus?: boolean };

/** What the page hands a viewer of one member. */
export interface MemberViewerProps {
  artifactId: string;
  versionId: string;
  file: ArtifactFile;
  /** The place to open at; absent for the start. */
  entry?: ViewerPlace | undefined;
  /** The place the person is at now. */
  onPlace?: ((place: ViewerPlace) => void) | undefined;
}
