import type { ReactNode } from "react";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { useDesignPicture } from "./use-design-picture";
import "./design-picture.css";

/** Wide enough for every cover, so the library, a ticket and a Chat share one. */
const COVER_WIDTH = 640;

/**
 * A Design's first screen as a picture, asked for once it is near. Until it is
 * there, a frame stands that fills in; `fallback` stands when there will be none.
 */
export function DesignPicture({
  artifactId,
  versionId,
  fallback = null,
}: {
  artifactId: string;
  versionId: string;
  fallback?: ReactNode;
}) {
  const [ref, near] = useNearViewport<HTMLSpanElement>();
  const { url, unavailable } = useDesignPicture(
    near ? { artifactId, versionId } : null,
    { width: COVER_WIDTH },
  );
  if (unavailable) return fallback;
  return (
    <span className="design-picture" ref={ref} aria-hidden="true">
      {url ? (
        <img src={url} alt="" />
      ) : (
        <span className="design-picture-waiting">
          <i />
          <i />
          <i />
        </span>
      )}
    </span>
  );
}
