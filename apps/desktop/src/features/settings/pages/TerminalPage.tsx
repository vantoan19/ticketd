import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { homeDir } from "@tauri-apps/api/path";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { FolderOpen } from "@/features/settings/icons";
import { Button } from "@/components/ui/button";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { PathText } from "@/components/ui/path-text";
import { Skeleton } from "@/components/ui/skeleton";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { sectionMeta } from "@/features/settings/settings-sections";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useTerminalClient, type TerminalClient } from "@/lib/api/terminal";
import { withoutVerbatim } from "@/lib/paths";

const SECTION_TITLE = "Default terminal folder";
const SECTION_CAPTION = "Changes apply to new terminals.";

function normalizeDefaultFolder(settings: unknown): string | null {
  if (
    typeof settings === "object" &&
    settings !== null &&
    "default_folder" in settings &&
    typeof settings.default_folder === "string" &&
    settings.default_folder.trim().length > 0
  ) {
    return settings.default_folder;
  }
  return null;
}

function folderDisplayName(path: string): string {
  const cleaned = withoutVerbatim(path);
  const trimmed = cleaned.replace(/[\\/]+$/, "");
  if (!trimmed) return cleaned;
  const cut = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  const name = cut >= 0 ? trimmed.slice(cut + 1) : trimmed;
  return name || cleaned;
}

async function defaultChooseFolder(
  defaultPath?: string,
): Promise<string | null> {
  const picked = await openDialog({
    directory: true,
    multiple: false,
    ...(defaultPath ? { defaultPath } : {}),
  });
  return typeof picked === "string" && picked.length > 0 ? picked : null;
}

function DefaultFolderSkeleton() {
  return (
    <div role="status" aria-label="Reading terminal settings">
      <SettingsList>
        <SettingsRow
          title={<Skeleton className="h-5 w-32" />}
          description={<Skeleton className="mt-1 h-4 w-56 max-w-full" />}
          trailing={<Skeleton className="h-8 w-24" />}
        />
      </SettingsList>
    </div>
  );
}

export function TerminalPage({
  client,
  chooseFolder,
}: {
  client?: Pick<TerminalClient, "settings" | "setSettings"> | undefined;
  chooseFolder?: ((defaultPath?: string) => Promise<string | null>) | undefined;
} = {}) {
  const contextClient = useTerminalClient();
  const activeClient = client ?? contextClient;
  const pickFolder = chooseFolder ?? defaultChooseFolder;

  const [loading, setLoading] = useState(true);
  const [defaultFolder, setDefaultFolder] = useState<string | null>(null);
  const [homeFolder, setHomeFolder] = useState<string | null>(null);
  const [loadFailure, setLoadFailure] = useState<FailureDescription | null>(
    null,
  );
  const [saveFailure, setSaveFailure] = useState<FailureDescription | null>(
    null,
  );
  const [savingAction, setSavingAction] = useState<"choose" | "reset" | null>(
    null,
  );
  const [attempt, setAttempt] = useState(0);

  const resetButton = useRef<HTMLButtonElement>(null);
  const changeButton = useRef<HTMLButtonElement>(null);
  const resetHeldFocus = useRef(false);
  useLayoutEffect(() => {
    if (savingAction !== null || !resetHeldFocus.current) return;
    resetHeldFocus.current = false;
    if (document.activeElement === document.body) {
      changeButton.current?.focus({ preventScroll: true });
    }
  }, [savingAction]);

  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    let current = true;
    void homeDir()
      .then((dir) => {
        if (!current || typeof dir !== "string") return;
        const cleaned = withoutVerbatim(dir).trim();
        if (!cleaned) return;
        const trimmed = cleaned.replace(/[\\/]+$/, "");
        setHomeFolder(trimmed || cleaned);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, []);

  useEffect(() => {
    let current = true;
    activeClient
      .settings()
      .then((settings) => {
        if (!current) return;
        setDefaultFolder(normalizeDefaultFolder(settings));
        setLoading(false);
      })
      .catch((reason: unknown) => {
        if (!current) return;
        setLoadFailure(describeFailure(reason, "read terminal settings"));
        setLoading(false);
      });
    return () => {
      current = false;
    };
  }, [activeClient, attempt]);

  const retryLoad = useCallback(() => {
    setLoading(true);
    setLoadFailure(null);
    setAttempt((value) => value + 1);
  }, []);

  const handleChangeFolder = useCallback(() => {
    if (savingAction !== null) return;
    setSavingAction("choose");
    setSaveFailure(null);
    void pickFolder(defaultFolder ?? undefined)
      .then((chosen) => {
        if (!chosen || !mountedRef.current) return null;
        return activeClient.setSettings({ default_folder: chosen });
      })
      .then((updated) => {
        if (!updated || !mountedRef.current) return;
        setDefaultFolder(normalizeDefaultFolder(updated));
      })
      .catch((reason: unknown) => {
        if (!mountedRef.current) return;
        setSaveFailure(
          describeFailure(reason, "change the default terminal folder"),
        );
      })
      .finally(() => {
        if (mountedRef.current) setSavingAction(null);
      });
  }, [activeClient, defaultFolder, pickFolder, savingAction]);

  const handleUseHomeFolder = useCallback(async () => {
    if (savingAction !== null) return;
    setSavingAction("reset");
    setSaveFailure(null);
    try {
      const updated = await activeClient.setSettings({ default_folder: null });
      if (!mountedRef.current) return;
      const folder = normalizeDefaultFolder(updated);
      resetHeldFocus.current =
        folder === null && document.activeElement === resetButton.current;
      setDefaultFolder(folder);
    } catch (reason) {
      if (!mountedRef.current) return;
      setSaveFailure(
        describeFailure(reason, "reset the default terminal folder"),
      );
    } finally {
      if (mountedRef.current) setSavingAction(null);
    }
  }, [activeClient, savingAction]);

  return (
    <SettingsPage {...sectionMeta("terminal")}>
      <SettingsSection title={SECTION_TITLE} caption={SECTION_CAPTION}>
        {loading ? (
          <DefaultFolderSkeleton />
        ) : loadFailure ? (
          <FailureState
            size="inline"
            failure={loadFailure}
            onRetry={retryLoad}
          />
        ) : (
          <>
            <SettingsList>
              <SettingsRow
                title={
                  defaultFolder === null
                    ? "Home folder"
                    : folderDisplayName(defaultFolder)
                }
                description={
                  defaultFolder === null ? (
                    homeFolder ? (
                      <span className="font-mono">{homeFolder}</span>
                    ) : (
                      "Your home folder on this computer."
                    )
                  ) : (
                    <PathText path={defaultFolder} layout="folder" />
                  )
                }
                trailing={
                  <>
                    {defaultFolder !== null && (
                      <Button
                        ref={resetButton}
                        type="button"
                        variant="ghost"
                        size="sm"
                        busy={savingAction === "reset"}
                        disabled={
                          savingAction !== null && savingAction !== "reset"
                        }
                        onClick={() => void handleUseHomeFolder()}
                      >
                        Use home folder
                      </Button>
                    )}
                    <Button
                      ref={changeButton}
                      type="button"
                      variant="outline"
                      size="sm"
                      busy={savingAction === "choose"}
                      disabled={
                        savingAction !== null && savingAction !== "choose"
                      }
                      onClick={handleChangeFolder}
                    >
                      <FolderOpen aria-hidden="true" />
                      Change…
                    </Button>
                  </>
                }
              />
            </SettingsList>
            {saveFailure && (
              <FailureAlert
                size="compact"
                className="mt-3"
                failure={saveFailure}
              />
            )}
          </>
        )}
      </SettingsSection>
    </SettingsPage>
  );
}
