/** Taking one screen elsewhere: a link to it, and its picture at double size. */
import { save } from "@tauri-apps/plugin-dialog";
import { useStatusLine } from "@/components/ui/use-status-line";
import { attachments } from "@/lib/api/attachments";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  designPictures,
  type DesignPictureRequest,
} from "@/lib/api/design-picture";
import { writeClipboard } from "@/lib/clipboard";
import type { Destination } from "../design-model";
import type { PictureSource } from "./use-screen-picture";

/** The widest picture the desktop draws. */
const WIDEST = 2560;
/** A picture that is not there yet is asked for this often. */
const TRIES = 3;
const AGAIN_MS = 1_000;

const request = (
  source: PictureSource,
  item: Destination,
): DesignPictureRequest => ({
  ...source,
  screen: item.id,
  width: Math.min(WIDEST, item.screen.width * 2),
  dark: document.documentElement.dataset.theme === "dark",
});

async function picture(source: PictureSource, item: Destination) {
  for (let asked = 1; asked <= TRIES; asked++) {
    const answer = await designPictures.take(request(source, item));
    if (answer.status === "ready") return answer.url;
    if (answer.status === "unavailable") break;
    await new Promise((resolve) => setTimeout(resolve, AGAIN_MS));
  }
  return null;
}

function png(url: string) {
  const bytes = atob(url.slice(url.indexOf(",") + 1));
  return new Blob(
    [Uint8Array.from(bytes, (letter) => letter.charCodeAt(0))],
    { type: "image/png" },
  );
}

/** Brackets and all that a link written in Markdown could not hold. */
const encoded = (id: string) =>
  encodeURIComponent(id).replace(
    /[!'()*]/g,
    (letter) => `%${letter.charCodeAt(0).toString(16).toUpperCase()}`,
  );

const fileName = (title: string) =>
  // eslint-disable-next-line no-control-regex
  title.replace(/[\u0000-\u001f<>:"/\\|?*]+/g, " ").trim() || "Screen";

export function useShare(source: PictureSource | null) {
  const statusLine = useStatusLine();
  if (!source) return null;
  const say = (message: string) => void statusLine.show({ message });
  const fail = (message: string) =>
    void statusLine.show({ message, tone: "error" });
  const none = (item: Destination) =>
    fail(`No picture can be made of ${item.title}`);

  return {
    async link(item: Destination) {
      const failure = await writeClipboard(
        attachments
          .workspaceId()
          .then(
            (workspace) =>
              `<ticketd://artifact/${workspace}/${source.artifactId}~${source.versionId}#screen=${encoded(item.id)}>`,
          ),
      );
      if (failure) fail(`Could not copy the link: ${failure}`);
      else say(`Copied a link to ${item.title}`);
    },
    async copyPicture(item: Destination) {
      let missing = false;
      // WebKit wants the clipboard asked while the press is still going on, so
      // the picture is handed over as a promise.
      const drawn = picture(source, item)
        .then((url) => {
          if (url) return png(url);
          throw new Error("no picture");
        })
        .catch((error: unknown) => {
          missing = true;
          throw error;
        });
      try {
        await navigator.clipboard.write([
          new ClipboardItem({ "image/png": drawn }),
        ]);
        say(`Copied ${item.title} as a picture`);
      } catch {
        if (missing) none(item);
        else fail("Could not copy the picture: the clipboard refused it");
      }
    },
    async download(item: Destination) {
      try {
        const destination = await save({
          title: "Save picture",
          defaultPath: `${fileName(item.title)}.png`,
          filters: [{ name: "PNG image", extensions: ["png"] }],
        });
        if (!destination) return;
        for (let asked = 1; asked <= TRIES; asked++) {
          if (await designPictures.save(request(source, item), destination))
            return say(`Saved ${item.title}`);
          await new Promise((resolve) => setTimeout(resolve, AGAIN_MS));
        }
        none(item);
      } catch (error) {
        const failure = describeFailure(error, "save the picture");
        fail(`${failure.title}. ${failure.sentence}`);
      }
    },
  };
}
