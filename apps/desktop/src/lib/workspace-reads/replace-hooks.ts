const listeners = new Set<() => void>();

/**
 * Registers a zero-argument cache reset to run whenever the whole Workspace is
 * replaced (restore, download replacement, etc.). Kept in a zero-dependency
 * leaf so module caches imported by test setup do not transitively load Tauri
 * IPC bindings.
 */
export function registerReplaceReset(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Runs every registered Workspace-replacement cache reset. */
export function runReplaceResets(): void {
  for (const listener of listeners) {
    listener();
  }
}
