import { useEffect, useState } from "react";
import { workspaceClient } from "@/lib/api/workspace";

/** The workspace file's path, or null until it is known. */
export function useWorkspaceLocation(): string | null {
  const [path, setPath] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    void workspaceClient.location().then(
      (value) => {
        if (active) setPath(value);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, []);
  return path;
}
