import { createContext } from "react";

/**
 * A viewer that gives the view bar a footer of its own (side by side comparison).
 * The bar is drawn into `host`, outside the stage, and `label` says which File it
 * controls.
 */
export const DockedViewBar = createContext<{
  host: HTMLElement | null;
  label: string;
} | null>(null);
