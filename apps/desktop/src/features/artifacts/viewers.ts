import type { ComponentType } from "react";
import type { ArtifactType, ArtifactView } from "@/lib/api/artifacts";
import { DesignArtifactViewer } from "./design/DesignArtifactViewer";
import { PresentationArtifact } from "./presentation-artifact";
import { SpreadsheetArtifact } from "./spreadsheet-artifact";
import type { ViewerPlace } from "./viewer-place";

export interface ArtifactViewerProps {
  view: ArtifactView;
  /** The place to open at; absent for the start. */
  entry?: ViewerPlace | undefined;
  /** The library is out of the way. */
  expanded: boolean;
  /** The place the person is at now. */
  onPlace?: ((place: ViewerPlace) => void) | undefined;
}

/** The viewer of each type. A type without one shows its primary File's preview. */
export const artifactViewers: Partial<
  Record<ArtifactType, ComponentType<ArtifactViewerProps>>
> = {
  design: DesignArtifactViewer,
  presentation: PresentationArtifact,
  spreadsheet: SpreadsheetArtifact,
};
