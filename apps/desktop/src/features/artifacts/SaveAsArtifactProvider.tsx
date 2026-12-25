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
  /** `overtaken` is a save kept aside because a newer version took current. */
  onSaved: (
    view: ArtifactView,
    overtaken?: { draftId: string; baseId: string },
  ) => void;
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
            onConflict={(view, draftId, baseId) => {
              setFileId(null);
              onSaved(view, { draftId, baseId });
            }}
          />
        </Suspense>
      )}
    </SaveAsArtifactContext>
  );
}
