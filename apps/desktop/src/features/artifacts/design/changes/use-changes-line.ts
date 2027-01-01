import { createElement, useContext, useEffect } from "react";
import { ChangesLine } from "./ChangesLine";
import { ChangesContext } from "./context";

/** For FieldSlot: nothing unless a new version has something to say. */
export function useChangesLine(viewer: Element | null) {
  const changes = useContext(ChangesContext);
  // Outlines stay until the person does something where this Design is in sight.
  const setFlash = changes?.setFlash;
  useEffect(() => {
    if (!setFlash) return;
    const done = () => {
      if (!viewer?.closest("[inert], [hidden]")) setFlash(false);
    };
    const events = ["pointerdown", "keydown", "wheel"] as const;
    for (const type of events) window.addEventListener(type, done, true);
    return () => {
      for (const type of events) window.removeEventListener(type, done, true);
    };
  }, [setFlash, viewer]);
  return (
    changes &&
    !changes.over &&
    createElement(ChangesLine, {
      key: changes.changes.base_version_id,
      changes,
    })
  );
}
