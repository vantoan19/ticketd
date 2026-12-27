import {
  createContext,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
} from "react";
import { artifacts, type ArtifactView } from "@/lib/api/artifacts";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { syncApi } from "@/lib/sync-api";
import { skip, useRead, useWrote } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "./artifact-reads";

/** The Files one version lacks here, and the last try to get them. */
export type MissingFilesTry = {
  trying: boolean;
  failure: FailureDescription | null;
  /** Cleanup removed the version, so nothing can bring its Files back. */
  removed: boolean;
  retry: () => void;
};

/** The try for the version on screen, for the viewers that say what is missing. */
export const MissingFilesContext = createContext<MissingFilesTry | null>(null);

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
  const [tries, setTries] = useState<
    Record<string, Pick<MissingFilesTry, "trying" | "failure">>
  >({});
  const incomplete = view !== undefined && missingIn(view).length > 0;
  const versions = useRead(artifactVersionsRead, incomplete ? view.id : skip);
  const version = versions.value?.find((each) => each.id === view?.version_id);

  async function get({ id, version_id: versionId }: ArtifactView) {
    const say = (failure: FailureDescription | null, trying = false) =>
      setTries((all) => ({ ...all, [versionId]: { trying, failure } }));
    say(null, true);
    try {
      const got = await artifacts.download(id, versionId);
      await wrote();
      say(stillMissing(got));
    } catch (reason) {
      say(describeFailure(reason, "get the missing Files"));
    }
  }

  // Where Files download when opened, opening a version is what fetches them: once,
  // so a download that failed waits for Retry.
  const absent = incomplete && version?.removed === false ? version.id : null;
  const asked = useRef(new Set<string>());
  const getWhenOpened = useEffectEvent(async () => {
    const { attachment_download } = await syncApi.settings();
    if (view && attachment_download === "on_open") await get(view);
  });
  useEffect(() => {
    if (!absent || asked.current.has(absent)) return;
    asked.current.add(absent);
    // Without the setting nothing is fetched, and Retry is still there.
    getWhenOpened().catch(() => {});
  }, [absent]);

  const last = view && tries[view.version_id];
  return {
    trying: last?.trying ?? false,
    failure: last?.failure ?? null,
    removed: version?.removed ?? false,
    retry: () => {
      if (view) void get(view);
    },
  };
}
