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
 * the desktop no longer serves it. Returns what stops the keeping; its `check`
 * asks at once, for when something in the Workspace changed.
 */
export function keepPreviewAlive(token: string, onEnded: () => void) {
  let kept = true;
  const stop = () => {
    kept = false;
    window.clearInterval(timer);
  };
  const check = () => {
    if (!kept) return;
    attachments.renewHtmlPreview(token).then(
      (served) => {
        if (served || !kept) return;
        stop();
        onEnded();
      },
      // Not an answer about the preview, so ask again next time.
      () => {},
    );
  };
  const timer = window.setInterval(check, RENEW_EVERY);
  return Object.assign(stop, { check });
}
