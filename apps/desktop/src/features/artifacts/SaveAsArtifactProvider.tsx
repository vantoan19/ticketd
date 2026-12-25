import { lazy, Suspense, useState, type ReactNode } from "react";
import { useSteady } from "@/lib/steady";
import type { ArtifactSource, ArtifactView } from "@/lib/api/artifacts";
import { SaveAsArtifactContext, SaveChatFileContext } from "./save-as-artifact";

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
  const [saving, setSaving] = useState<{
    source: ArtifactSource;
    onSaved?: (view: ArtifactView) => void;
  } | null>(null);
  // Steady, so a page showing Files is not drawn again with the window.
  const saveFile = useSteady((id: string) =>
    setSaving({ source: { kind: "file", id } }),
  );
  const saveChatFile = useSteady(
    (source: ArtifactSource, shown: (view: ArtifactView) => void) =>
      setSaving({ source, onSaved: shown }),
  );
  return (
    <SaveAsArtifactContext value={saveFile}>
      <SaveChatFileContext value={saveChatFile}>{children}</SaveChatFileContext>
      {saving && (
        <Suspense fallback={null}>
          <SaveArtifactDialog
            source={saving.source}
            onClose={() => setSaving(null)}
            onSaved={(view) => {
              setSaving(null);
              (saving.onSaved ?? onSaved)(view);
            }}
            onConflict={(view, draftId, baseId) => {
              setSaving(null);
              onSaved(view, { draftId, baseId });
            }}
          />
        </Suspense>
      )}
    </SaveAsArtifactContext>
  );
}
