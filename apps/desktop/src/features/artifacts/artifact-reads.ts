import {
  artifacts,
  type ArtifactLibraryEntry,
  type ArtifactLibraryFilterValues,
  type ArtifactLibraryPage,
  type ArtifactLibraryQuery,
} from "@/lib/api/artifacts";
import { pagedRead, read } from "@/lib/workspace-reads";

/** Entries per page of the library; more load as the list is scrolled. */
export const ARTIFACT_PAGE = 100;

export type ArtifactFilters = Omit<ArtifactLibraryQuery, "limit" | "offset">;

export type ArtifactList = {
  entries: ArtifactLibraryEntry[];
  total: number;
};

export const artifactLibraryRead = pagedRead<
  ArtifactFilters,
  ArtifactList,
  ArtifactLibraryPage
>({
  key: "artifact-library",
  call: (filters, offset) =>
    artifacts.library({ ...filters, limit: ARTIFACT_PAGE, offset }),
  next: (page, pages) => {
    const loaded = pages.reduce((sum, each) => sum + each.entries.length, 0);
    return page.entries.length && loaded < page.total ? loaded : null;
  },
  join: (pages) => ({
    entries: pages.flatMap((page) => page.entries),
    total: pages.at(-1)?.total ?? 0,
  }),
  failure: "load Artifacts",
  more: "load more Artifacts",
});

export const artifactRead = read({
  key: "artifact",
  call: ({ id, version }: { id: string; version: string | null }) =>
    artifacts.open(id, version ?? undefined),
  failure: "open this Artifact",
});

export const artifactVersionsRead = read({
  key: "artifact-versions",
  call: (id: string) => artifacts.versions(id),
  failure: "load the versions",
});

export const artifactFilterValuesRead = read<null, ArtifactLibraryFilterValues>(
  {
    key: "artifact-filter-values",
    call: () => artifacts.filterValues(),
    failure: "load the filters",
  },
);
