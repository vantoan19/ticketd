import { useEffect, useState } from "react";
import {
  useDesignPicture,
  type ScreenSource,
  type VersionPictures,
} from "../../design-picture/use-design-picture";

export type { ScreenSource };
/** The pictures of a saved version. */
export type PictureSource = VersionPictures;

/** What stands for one screen, and whether its page runs when it is near. */
export type ScreenPicture = {
  source: ScreenSource | null;
  runs: boolean;
  earlier?: ScreenSource;
};

/**
 * The picture of one screen at one width, or none while `width` is null. A new
 * picture takes the old one's place only once it is decoded, so nothing blinks.
 * Until the first one is there, `earlier` may stand in with what it already has.
 */
export function useScreenPicture(
  source: ScreenSource | null,
  screen: string,
  width: number | null,
  earlier: ScreenSource | null = null,
  savedOnly = false,
) {
  const of = { screen, width: width ?? 0, discardWhenUnused: true };
  // Pictures of screens out of sight are not kept in memory.
  const { url, unavailable, why, missing, warning } = useDesignPicture(
    width ? source : null,
    of,
  );
  const [decoded, setDecoded] = useState<{
    url: string;
    unfinished: boolean;
  } | null>(null);
  const before = useDesignPicture(
    width && !url && !decoded ? earlier : null,
    of,
  );
  const next = url ?? before.url;
  const unfinished = !!url && !!source && "attemptId" in source;
  useEffect(() => {
    if (!next) return;
    let wanted = true;
    const show = () => wanted && setDecoded({ url: next, unfinished });
    const image = new Image();
    image.src = next;
    void Promise.resolve(image.decode?.()).then(show, show);
    return () => {
      wanted = false;
    };
  }, [next, unfinished]);
  // A picture stays until the next one is there. Walking past a version draws
  // none, and there the picture of another version does not stand in.
  const gone = missing && !earlier && (unavailable || !!source?.stored);
  if ((!width || gone) && decoded !== null) setDecoded(null);
  return {
    url:
      width && !(savedOnly && decoded?.unfinished)
        ? (decoded?.url ?? null)
        : null,
    unavailable,
    why,
    warning,
  };
}
