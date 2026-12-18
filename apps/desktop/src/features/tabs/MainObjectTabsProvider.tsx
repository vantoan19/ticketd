import { useMemo, useState, type ReactNode } from "react";
import {
  createMainObjectTabsRegistry,
  type MainObjectTabsRegistry,
} from "./main-object-tabs";
import {
  EMPTY_EXTENSIONS,
  MainObjectTabsContext,
  type MainObjectTabsContextValue,
  type MainObjectTabsExtensions,
} from "./main-object-tabs-context";

/**
 * Shares device-local per-main-object tab stores (`chat:<id>`, `ticket:<ref>`,
 * `plan:<id>`), cross-main-object Tabs panel open-state/width continuity, and
 * pluggable tab-kind renderers across the desktop shell.
 */
export function MainObjectTabsProvider({
  children,
  registry: externalRegistry,
  storage,
  extensions = EMPTY_EXTENSIONS,
}: {
  children: ReactNode;
  registry?: MainObjectTabsRegistry | undefined;
  storage?: Storage | undefined;
  extensions?: MainObjectTabsExtensions | undefined;
}) {
  const [internalRegistry] = useState(() =>
    createMainObjectTabsRegistry(storage ? { storage } : undefined),
  );
  const registry = externalRegistry ?? internalRegistry;
  const value = useMemo<MainObjectTabsContextValue>(
    () => ({ registry, extensions }),
    [registry, extensions],
  );
  return (
    <MainObjectTabsContext.Provider value={value}>
      {children}
    </MainObjectTabsContext.Provider>
  );
}
