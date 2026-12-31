import { attachments, type HtmlPreviewSession } from "@/lib/api/attachments";

/** Well inside the 30 idle minutes after which the desktop ends a preview. */
const RENEW_EVERY = 5 * 60_000;

export function previewPageBase(session: HtmlPreviewSession) {
  return `/p/${session.token}/`;
}

/** A page's address. Folders stay folders: the server refuses an encoded slash. */
export function previewPageUrl(session: HtmlPreviewSession, path: string) {
  const encodedPath = path.split("/").map(encodeURIComponent).join("/");
  return session.origin + previewPageBase(session) + encodedPath;
}

/**
 * Keeps a preview that is on screen from ending. `onEnded` is called once, when
 * the desktop no longer serves it. Returns what stops the keeping.
 */
export function keepPreviewAlive(token: string, onEnded: () => void) {
  let kept = true;
  const stop = () => {
    kept = false;
    window.clearInterval(timer);
  };
  const timer = window.setInterval(() => {
    attachments.renewHtmlPreview(token).then(
      (served) => {
        if (served || !kept) return;
        stop();
        onEnded();
      },
      // Not an answer about the preview, so ask again next time.
      () => {},
    );
  }, RENEW_EVERY);
  return stop;
}
