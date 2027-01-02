/** What an open canvas needs to know about the time line beside it. */
import { createContext } from "react";

export type TimeLineControl = {
  /** The line stands where the field is, so the field stands back. */
  open: boolean;
  close: () => void;
  /** Where on the canvas the line is drawn. */
  setPlace: (element: HTMLElement | null) => void;
};

export const TimeLineContext = createContext<TimeLineControl | null>(null);
