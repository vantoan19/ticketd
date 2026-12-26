import { useState } from "react";
import { artifacts, type ArtifactView } from "@/lib/api/artifacts";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";

/** The Files one version lacks here, and the last try to get them. */
export type MissingFilesTry = {
  trying: boolean;
  failure: FailureDescription | null;
  retry: () => void;
};

export const missingIn = (view: ArtifactView) =>
  view.files.filter((file) => file.missing !== null);

/** Fetching succeeds as a whole even when storage lacks some of the Files. */
function stillMissing(view: ArtifactView): FailureDescription | null {
  const names = missingIn(view).map((file) => file.filename);
  if (!names.length) return null;
  const what = names.length === 1 ? names[0] : `${names.length} Files`;
  return {
    code: "not_found",
    title: "Couldn't get every File",
    sentence: `Sync could not deliver ${what}. The rest of this version is safe.`,
    action: "retry",
    details: names.join("\n"),
  };
}

/** Gets the Files the shown version lacks on this computer. */
export function useMissingFiles(
  view: ArtifactView | undefined,
): MissingFilesTry {
  const wrote = useWrote();
  const [last, setLast] = useState<{
    versionId: string;
    trying: boolean;
    failure: FailureDescription | null;
  }>();
  const now = last?.versionId === view?.version_id ? last : undefined;
  async function get({ id, version_id: versionId }: ArtifactView) {
    setLast({ versionId, trying: true, failure: null });
    let failure: FailureDescription | null;
    try {
      const got = await artifacts.download(id, versionId);
      await wrote();
      failure = stillMissing(got);
    } catch (reason) {
      failure = describeFailure(reason, "get the missing Files");
    }
    // Another version may have been asked for since.
    setLast((last) =>
      last?.versionId === versionId
        ? { versionId, trying: false, failure }
        : last,
    );
  }
  return {
    trying: now?.trying ?? false,
    failure: now?.failure ?? null,
    retry: () => {
      if (view) void get(view);
    },
  };
}
