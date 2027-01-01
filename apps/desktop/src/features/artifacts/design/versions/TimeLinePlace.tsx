/** The bottom of the canvas: the time line while it is open, else the field. */
import { useContext, type ReactNode } from "react";
import { PreviewDiscussionContext } from "../../preview-discussion";
import { TimeLineContext } from "./context";

export function TimeLinePlace({ children }: { children?: ReactNode }) {
  const line = useContext(TimeLineContext);
  const open = line?.open;
  const setPlace = line?.setPlace;
  // A field that stands in the conversation does not give way to the line.
  const away = !!useContext(PreviewDiscussionContext)?.fieldPlace;
  return (
    <>
      {(!open || away) && children}
      {open && <div ref={setPlace} />}
    </>
  );
}
