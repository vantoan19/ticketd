/** The places in the Artifact's header that an open canvas fills. */
import { createContext } from "react";

export type CanvasHeader = {
  /** After the version: the path to the screen you are at. */
  path: HTMLElement | null;
  /** Before the header's own buttons: Play. */
  actions: HTMLElement | null;
  /** The state of the work shown on the canvas. */
  state: HTMLElement | null;
  /** Lets the header's title show all screens; null while no canvas is open. */
  bindAll: (all: (() => void) | null) => void;
};

export const CanvasHeaderContext = createContext<CanvasHeader | null>(null);
