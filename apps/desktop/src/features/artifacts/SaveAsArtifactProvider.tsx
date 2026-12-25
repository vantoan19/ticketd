import { lazy, Suspense, useState, type ReactNode } from "react";
import type { ArtifactView } from "@/lib/api/artifacts";
import { SaveAsArtifactContext } from "./save-as-artifact";

const SaveArtifactDialog = lazy(() =>
  import("./SaveArtifactDialog").then((module) => ({
    default: module.SaveArtifactDialog,
  })),
);

export function SaveAsArtifactProvider({
  onSaved,
  children,
}: {
  onSaved: (view: ArtifactView) => void;
  children: ReactNode;
}) {
  const [fileId, setFileId] = useState<string | null>(null);
  return (
    <SaveAsArtifactContext value={setFileId}>
      {children}
      {fileId && (
        <Suspense fallback={null}>
          <SaveArtifactDialog
            source={{ kind: "file", id: fileId }}
            onClose={() => setFileId(null)}
            onSaved={(view) => {
              setFileId(null);
              onSaved(view);
            }}
          />
        </Suspense>
      )}
    </SaveAsArtifactContext>
  );
}
