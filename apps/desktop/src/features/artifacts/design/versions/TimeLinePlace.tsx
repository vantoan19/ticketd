/** The bottom of the canvas: the time line while it is open, else the field. */
import { useContext, type ReactNode } from "react";
import { TimeLineContext } from "./context";

export function TimeLinePlace({ children }: { children?: ReactNode }) {
  const line = useContext(TimeLineContext);
  const open = line?.open;
  const setPlace = line?.setPlace;
  if (!open) return <>{children}</>;
  return <div ref={setPlace} />;
}
