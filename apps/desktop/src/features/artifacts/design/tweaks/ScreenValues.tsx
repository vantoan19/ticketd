/** The draft's values, and the one being turned, shown on a live page. */
import { useContext, useEffect, useMemo, useSyncExternalStore } from "react";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { DesignValueEdit } from "@/lib/api/design-hand";
import { TweakContext, type TweakPreview } from "./context";

const NOTHING: TweakPreview = { turning: null, marked: null };
const idle = () => () => {};

export function ScreenValues({
  session,
  frame,
  file,
  values,
}: {
  session: HtmlPreviewSession;
  frame: HTMLIFrameElement;
  file: string;
  /** The draft's changes to this page, oldest first. */
  values: readonly DesignValueEdit[];
}) {
  const store = useContext(TweakContext);
  const { turning, marked } = useSyncExternalStore(
    store?.subscribe ?? idle,
    store?.get ?? (() => NOTHING),
  );
  const shown = useMemo(() => {
    const all = new Map(values.map((edit) => [edit.variable, edit.to]));
    if (turning?.file === file) all.set(turning.variable, turning.value);
    return JSON.stringify([...all].map(([name, value]) => ({ name, value })));
  }, [values, turning, file]);
  const mark = marked?.file === file ? marked.variable : null;

  useEffect(() => {
    const post = (message: object) =>
      frame.contentWindow?.postMessage(
        { ...message, nonce: session.nonce },
        session.origin,
      );
    const apply = () => {
      post({ type: "values-apply", values: JSON.parse(shown) as unknown });
      post({ type: "values-mark", name: mark });
    };
    apply();
    frame.addEventListener("load", apply);
    return () => frame.removeEventListener("load", apply);
  }, [frame, session, shown, mark]);
  return null;
}
