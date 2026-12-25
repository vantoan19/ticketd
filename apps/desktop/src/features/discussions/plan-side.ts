/** The side column of a Plan's page, which its discussions take over from Details. */
import { createContext } from "react";

export type PlanSide = {
  /** Null where the page has no room for a column; the panel then stays in the record. */
  host: HTMLElement | null;
  /** Says the column is taken, with the way to close what took it. Returns the release. */
  claim: (close: () => void) => () => void;
};

export const PlanSideContext = createContext<PlanSide | null>(null);
