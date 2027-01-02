import { useEffect, useState, useSyncExternalStore } from "react";
import { skip, useRead } from "@/lib/workspace-reads";
import { designPictureRead } from "./design-picture-reads";

/** How long to wait before asking again for a picture that is not there yet. */
const AGAIN_MS = [2_000, 5_000, 15_000, 60_000];

function watchTheme(changed: () => void) {
  const observer = new MutationObserver(changed);
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme"],
  });
  return () => observer.disconnect();
}

const useDark = () =>
  useSyncExternalStore(
    watchTheme,
    () => document.documentElement.dataset.theme === "dark",
  );

export type VersionPictures = {
  artifactId: string;
  versionId: string;
  /** Only pictures already drawn, while the version is being walked past. */
  stored?: boolean;
};

/** A saved version, or the Files one screen of unfinished work is drawn from. */
export type ScreenSource =
  VersionPictures | { attemptId: string; contents: string; stored?: undefined };

/**
 * The picture of a screen in the app's theme. `url` is null until there
 * is one; `unavailable` says there never will be, so something else should stand.
 */
export function useDesignPicture(
  of: ScreenSource | null,
  {
    screen = null,
    width,
    discardWhenUnused = false,
  }: {
    screen?: string | null;
    width: number;
    /** Forget the picture as soon as nothing shows it, where there are many. */
    discardWhenUnused?: boolean;
  },
) {
  const dark = useDark();
  const picture = useRead(
    designPictureRead,
    of
      ? "attemptId" in of
        ? { ...of, screen: screen!, width, dark }
        : { ...of, screen, width, dark }
      : skip,
    { discardWhenUnused },
  );
  // Who asks only for what is drawn does not wait for the rest.
  // A File that cannot be read here may come back, so it is asked for again.
  const later =
    (picture.value?.status === "later" || picture.value?.status === "absent") &&
    !of?.stored;
  const [asked, setAsked] = useState(0);
  const retry = picture.retry;
  useEffect(() => {
    if (!later) return;
    const timer = setTimeout(
      () => {
        setAsked((count) => count + 1);
        void retry();
      },
      AGAIN_MS[Math.min(asked, AGAIN_MS.length - 1)],
    );
    return () => clearTimeout(timer);
  }, [later, asked, retry]);
  const status = picture.value?.status;
  return {
    /** Answered that there is none. */
    missing: !!picture.value && picture.value.status !== "ready",
    url: picture.value?.status === "ready" ? picture.value.url : null,
    /** Why the picture was not written to disk. */
    warning:
      picture.value?.status === "ready"
        ? (picture.value.warning ?? null)
        : null,
    unavailable:
      status === "unavailable" ||
      status === "unsupported" ||
      status === "stuck" ||
      status === "leaves" ||
      status === "absent" ||
      (!picture.value && picture.failure !== null),
    /**
     * Why there is none: the computer, a page that stops responding or leaves by
     * itself, a File.
     */
    why:
      status === "unsupported" ||
      status === "stuck" ||
      status === "leaves" ||
      status === "absent"
        ? status
        : null,
  };
}
