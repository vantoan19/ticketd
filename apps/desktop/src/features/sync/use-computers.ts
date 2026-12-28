import { useEffect, useState } from "react";
import {
  syncApi,
  type SyncDevice,
  type SyncSettings,
  type SyncStatus,
} from "@/lib/sync-api";

/** This computer's name and the computers that share the Workspace; read again after each run. */
export function useComputers(status: SyncStatus | null) {
  const [settings, setSettings] = useState<SyncSettings | null>(null);
  const [devices, setDevices] = useState<SyncDevice[]>([]);
  const connected = status?.connection === "connected";
  const syncedAt = status?.last_synced_at;
  useEffect(() => {
    let current = true;
    // The picture still stands without names, so a failed read says nothing here.
    void syncApi.settings().then(
      (read) => {
        if (current) setSettings(read);
      },
      () => {},
    );
    if (connected) {
      void syncApi.devices().then(
        (read) => {
          if (current) setDevices(read);
        },
        () => {},
      );
    }
    return () => {
      current = false;
    };
  }, [connected, syncedAt]);
  return {
    settings,
    setSettings,
    others: connected ? devices.filter((device) => !device.this) : [],
  };
}
