import { useEffect, useState } from "react";
import { useDesignPicture } from "../../design-picture/use-design-picture";

export type PictureSource = {
  artifactId: string;
  versionId: string;
  /** Only pictures already drawn, while the version is being walked past. */
  stored?: boolean;
};

/**
 * The picture of one screen at one width, or none while `width` is null. A new
 * picture takes the old one's place only once it is decoded, so nothing blinks.
 */
export function useScreenPicture(
  source: PictureSource | null,
  screen: string,
  width: number | null,
) {
  const { url, unavailable, why, missing, warning } = useDesignPicture(
    width ? source : null,
    {
      screen,
      width: width ?? 0,
      // Pictures of screens out of sight are not kept in memory.
      discardWhenUnused: true,
    },
  );
  const [decoded, setDecoded] = useState<string | null>(null);
  useEffect(() => {
    if (!url) return;
    let wanted = true;
    const show = () => wanted && setDecoded(url);
    const image = new Image();
    image.src = url;
    void Promise.resolve(image.decode?.()).then(show, show);
    return () => {
      wanted = false;
    };
  }, [url]);
  // A picture stays until the next one is there. Walking past a version draws
  // none, and there the picture of another version does not stand in.
  const gone = missing && (unavailable || !!source?.stored);
  if ((!width || gone) && decoded !== null) setDecoded(null);
  return { url: width ? decoded : null, unavailable, why, warning };
}
