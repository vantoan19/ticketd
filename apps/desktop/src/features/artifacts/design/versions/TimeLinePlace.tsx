/** The bottom of the canvas: the time line while it is open, else the field. */
import { useContext, type ReactNode } from "react";
import { TimeLineContext } from "./context";

export function TimeLinePlace({ children }: { children?: ReactNode }) {
  const line = useContext(TimeLineContext);
  if (!line?.open) return <>{children}</>;
  return <div ref={line.place} />;
}
