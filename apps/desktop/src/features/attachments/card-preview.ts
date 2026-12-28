import { attachments, type PreviewInfo } from "@/lib/api/attachments";

const reading = new Map<string, Promise<PreviewInfo>>();
/** What it takes to draw a picture. Its stored version fixes both. */
type KnownPicture = Pick<PreviewInfo, "media_type" | "picture">;
/** The pictures thumbnails showed last, by file and stored version. */
const shown = new Map<string, KnownPicture>();
const SHOWN = 500;
let identifying: Promise<string> | null = null;

/** The Workspace id, as a card needs it: every card of a list asks at once, and one read answers all. */
export function cardWorkspace() {
  identifying ??= attachments.workspaceId().finally(() => {
    identifying = null;
  });
  return identifying;
}

/**
 * A card's read of a file's preview facts. A card asks twice at once (for its still
 * and for the Missing caption), and they share one read: the second asker gets the
 * answer already on its way. A later ask reads again.
 */
export function readCardPreview(
  workspace: string,
  id: string,
  locator: string,
) {
  const key = `${workspace}/${id}/${locator}`;
  let read = reading.get(key);
  if (!read) {
    read = attachments
      .preview(workspace, id, true)
      .then((info) => {
        const version = `${id}/${locator}`;
        shown.delete(version);
        if (
          info.status === "available" &&
          info.media_type?.startsWith("image/")
        ) {
          const { media_type, picture } = info;
          shown.set(version, { media_type, picture });
          if (shown.size > SHOWN) shown.delete(shown.keys().next().value!);
        }
        return info;
      })
      .finally(() => {
        reading.delete(key);
      });
    reading.set(key, read);
  }
  return read;
}

/**
 * What a thumbnail read about a picture, for the viewer to draw it while it reads
 * the file again. The file's uses, home and status can have changed since.
 */
export function shownPicture(id: string, locator: string) {
  return shown.get(`${id}/${locator}`);
}
