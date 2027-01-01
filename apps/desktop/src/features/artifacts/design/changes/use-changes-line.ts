import { createElement, useContext } from "react";
import { ChangesLine } from "./ChangesLine";
import { ChangesContext } from "./context";

/** For FieldSlot: nothing unless a new version has something to say. */
export function useChangesLine() {
  const changes = useContext(ChangesContext);
  return (
    changes &&
    !changes.over &&
    createElement(ChangesLine, {
      key: changes.changes.base_version_id,
      changes,
    })
  );
}
