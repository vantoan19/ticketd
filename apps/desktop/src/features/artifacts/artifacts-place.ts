import type { ArtifactFilters } from "./artifact-reads";

/** What Artifacts shows when you leave it. It unmounts on leave. */
export interface ArtifactsPlace {
  filters: ArtifactFilters;
  gallery: boolean;
  /** Group the library by Project. */
  byProject?: boolean;
  /** The open Artifact, with the version asked for when it is not current. */
  open: {
    id: string;
    version: string | null;
    /** An attempt to show; without an ID, one that has no Artifact yet. */
    attempt?: string;
  } | null;
  details: boolean;
  /** Version history takes the details' place; only one is ever open. */
  history: boolean;
  /** The discussion takes their place too. */
  discussion?: boolean;
  expanded: boolean;
  /** A save from another page that a newer version overtook. */
  draft?: string | undefined;
}

export const ARTIFACTS_PLACE_KEY = "artifacts";

export const everything: ArtifactFilters = {
  view: "all",
  project_id: null,
  text: "",
  types: [],
  tags: [],
  author: null,
  ticket_id: null,
  plan_id: null,
  changed_since: null,
  changed_until: null,
};

export const freshArtifactsPlace: ArtifactsPlace = {
  filters: everything,
  gallery: false,
  open: null,
  details: false,
  history: false,
  expanded: false,
};
