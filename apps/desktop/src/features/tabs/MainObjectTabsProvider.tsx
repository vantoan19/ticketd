import { useMemo, useState, type ReactNode } from "react";
import { createOwnerTabsRegistry, type OwnerTabsRegistry } from "./owner-tabs";
import type { OwnerTabsRuntimeOptions } from "./owner-tabs-runtime";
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
  runtime,
}: {
  children: ReactNode;
  registry?: OwnerTabsRegistry | undefined;
  storage?: Storage | undefined;
  extensions?: MainObjectTabsExtensions | undefined;
  /** Test seams for the Terminal and Browser runtime. */
  runtime?: OwnerTabsRuntimeOptions | undefined;
}) {
  const [internalRegistry] = useState(() =>
    createOwnerTabsRegistry(storage ? { storage } : undefined),
  );
  const registry = externalRegistry ?? internalRegistry;
  const value = useMemo<MainObjectTabsContextValue>(
    () => ({ registry, extensions, runtime }),
    [registry, extensions, runtime],
  );
  return (
    <MainObjectTabsContext.Provider value={value}>
      {children}
    </MainObjectTabsContext.Provider>
  );
}
