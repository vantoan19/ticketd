import { createContext } from "react";

/** A Chat connector dialog can defer CLI folder requests until it exits. */
export const PausePluginFolderRequests = createContext<
  (() => () => void) | null
>(null);
