import { useCallback, useEffect, useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  syncApi,
  type SyncDevice,
  type SyncSettings,
  type SyncStatus,
} from "@/lib/sync-api";
import { workspaceSyncBinding } from "./use-open-sync-folder";

/**
 * This computer's name/options and the computers that share the Workspace.
 * Settings are read once; the device list is keyed to the current Workspace
 * binding and refreshed after each sync run.
 */
export function useComputers(status: SyncStatus | null) {
  const [settings, setSettings] = useState<SyncSettings | null>(null);
  const [settingsFailure, setSettingsFailure] =
    useState<FailureDescription | null>(null);
  const [devicesState, setDevicesState] = useState<{
    binding: string;
    list: SyncDevice[];
  } | null>(null);
  const binding = workspaceSyncBinding(status);
  const syncedAt = status?.last_synced_at;
  // Drop stale devices on disconnect or Workspace switch so a prior Workspace never flashes.
  if (devicesState && devicesState.binding !== binding) {
    setDevicesState(null);
  }
  useEffect(() => {
    let current = true;
    syncApi
      .settings()
      .then((read) => {
        if (current) {
          setSettings(read);
          setSettingsFailure(null);
        }
      })
      .catch((reason: unknown) => {
        if (current)
          setSettingsFailure(describeFailure(reason, "read the sync settings"));
      });
    return () => {
      current = false;
    };
  }, []);
  useEffect(() => {
    if (!binding) return;
    let current = true;
    void syncApi.devices().then(
      (read) => {
        if (current) setDevicesState({ binding, list: read });
      },
      () => {
        if (current) setDevicesState({ binding, list: [] });
      },
    );
    return () => {
      current = false;
    };
  }, [binding, syncedAt]);
  const updateSettings = useCallback((next: SyncSettings) => {
    setSettings(next);
    setSettingsFailure(null);
  }, []);
  const devices =
    binding !== null && devicesState?.binding === binding
      ? devicesState.list
      : null;
  return {
    settings,
    settingsFailure,
    setSettings: updateSettings,
    others: devices === null ? null : devices.filter((device) => !device.this),
  };
}
