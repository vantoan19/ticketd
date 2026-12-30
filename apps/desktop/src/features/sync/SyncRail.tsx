import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  MapLink,
  Screen,
  StorageMark,
  type MapLinkState,
} from "@/features/settings/pictures";
import type { SyncDevice, SyncProvider, SyncStatus } from "@/lib/sync-api";
import { useNowSelector } from "@/lib/use-now";
import { agoWords } from "./sync-words";
import { storageName } from "./storage-name";

/** Other computers drawn before "Show all". */
const SHOWN = 3;

function DeviceLastSynced({ at }: { at: string | null }) {
  return useNowSelector((now) =>
    at ? (agoWords(at, now) ?? at) : "No changes yet",
  );
}

/**
 * This computer, the storage and the other computers, with what moves between them. During setup
 * it follows the choice: starting sends this Workspace up, joining brings the others’ down.
 */
export function SyncMap({
  status,
  name,
  others,
  devicesError = false,
  provider,
  way,
}: {
  status: SyncStatus | null;
  name: string | undefined;
  /** Other computers sharing this Workspace, or `null` while loading, failed, or disconnected. */
  others: SyncDevice[] | null;
  /** True when reading the device list failed, so the map does not claim zero computers. */
  devicesError?: boolean;
  provider: SyncProvider | null;
  way: "start" | "join" | null;
}) {
  const [all, setAll] = useState(false);
  const connected = status?.connection === "connected";
  const rawFirst = connected ? status.first_sync : null;
  const first = rawFirst && !status?.recovery ? rawFirst : null;
  const signedIn = connected || status?.connection === "choosing";
  const near: MapLinkState = !signedIn
    ? "off"
    : status?.recovery
      ? "broken"
      : first
        ? first.direction === "upload"
          ? "out"
          : "in"
        : connected
          ? "on"
          : "off";
  const joining = way === "join" && !connected;
  const list = others ?? [];
  const far: MapLinkState =
    connected && list.length > 0 && !rawFirst ? "on" : "off";
  const moved =
    first && first.total > 0
      ? Math.min(1, Math.max(0, first.done / first.total))
      : undefined;
  const badge =
    near === "broken" ? (
      <span className="map-badge">
        <DesktopIcon
          name={status?.recovery === "offline" ? "CloudOff" : "X"}
          size={12}
        />
      </span>
    ) : near === "off" && way ? (
      <span className="map-badge">
        <DesktopIcon name={joining ? "ArrowLeft" : "ArrowRight"} size={12} />
      </span>
    ) : undefined;
  return (
    <div className="sync-map">
      <div className="map-node">
        <Screen empty={joining || rawFirst?.direction === "download"} />
        <span className="map-name">{name ?? "This computer"}</span>
        <span className="map-note">This computer</span>
      </div>
      <MapLink state={near} moved={moved} badge={badge} />
      <div className="map-node map-storage" data-on={signedIn || undefined}>
        <span className="map-tile">
          {provider ? (
            <StorageMark provider={provider} size={22} />
          ) : (
            <DesktopIcon name="Cloud" size={20} />
          )}
        </span>
        <span className="map-name">
          {provider ? storageName(provider).full : "Your storage"}
        </span>
        {first ? (
          <span className="map-note">
            {first.total > 0
              ? `${Math.min(100, Math.floor((first.done / first.total) * 100))}%`
              : "Preparing…"}
          </span>
        ) : (
          !connected && (
            <span className="map-note">
              {signedIn
                ? "Signed in"
                : provider
                  ? "Not connected yet"
                  : "Drive or S3"}
            </span>
          )
        )}
      </div>
      <MapLink state={far} />
      {list.length === 0 ? (
        <div className="map-node" data-waiting={joining ? undefined : ""}>
          <Screen empty={!joining} />
          <span className="map-name">Your other computers</span>
          <span className="map-note">
            {connected && !first
              ? devicesError
                ? "Couldn't read computers"
                : others === null
                  ? "Checking…"
                  : "Join from Settings there"
              : joining
                ? "Already in sync"
                : "Join later"}
          </span>
        </div>
      ) : (
        <div className="map-others" data-state={far}>
          <ul aria-label="Your other computers">
            {(all ? list : list.slice(0, SHOWN)).map((device) => (
              <li key={device.id}>
                <Screen />
                <span>
                  <span className="map-name">{device.name}</span>
                  <span className="map-note">
                    <DeviceLastSynced at={device.last_synced_at} /> · T-
                    {device.code}
                  </span>
                </span>
              </li>
            ))}
          </ul>
          {list.length > SHOWN && (
            <Button
              variant="ghost"
              size="sm"
              aria-expanded={all}
              onClick={() => setAll(!all)}
            >
              {all ? "Show fewer" : `Show all ${list.length}`}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

export type RailState = "done" | "now" | "next" | "attention" | "quiet";

/**
 * One stop on the rail. A finished stop keeps the answer that was given and the way to change
 * it; the stop being answered opens in place; a later one shows only its name.
 */
export function RailStep({
  number,
  setting,
  icon,
  state,
  title,
  live,
  answer,
  action,
  children,
}: {
  number: number;
  /** The setting this stop holds, by the name Search lists it under. */
  setting?: string | undefined;
  /** Once everything is set up the stop shows what it is instead of a tick. */
  icon?: ReactNode;
  state: RailState;
  title: ReactNode;
  /** Reads the title and the answer out together when they change. */
  live?: "alert" | "status" | undefined;
  answer?: ReactNode;
  action?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <li
      className="rail-step"
      data-state={state}
      data-icon={icon ? "" : undefined}
      data-setting={setting}
      aria-current={state === "now" ? "step" : undefined}
    >
      <span className="rail-mark" aria-hidden="true">
        {icon ??
          (state === "done" ? (
            <DesktopIcon name="Check" size={14} />
          ) : state === "attention" ? (
            "!"
          ) : (
            number
          ))}
      </span>
      {children && state === "now" ? (
        <div className="rail-open">{children}</div>
      ) : (
        <>
          <div className="rail-words" role={live}>
            <p className="rail-title">
              {title}
              {state === "done" && !icon && (
                <span className="sr-only">, done</span>
              )}
            </p>
            {answer && <p className="rail-answer">{answer}</p>}
          </div>
          {action && <div className="rail-action">{action}</div>}
          {children && <div className="rail-below">{children}</div>}
        </>
      )}
    </li>
  );
}
