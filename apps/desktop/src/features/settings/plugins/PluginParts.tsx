import type { ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { IconTile } from "@/components/ui/icon-tile";
import "./plugins.css";

/** What a plugin brings, changes or leaves out: one row for each thing. */
export function PluginParts({ children }: { children: ReactNode }) {
  return (
    <ul className="plugin-folder-parts" role="list">
      {children}
    </ul>
  );
}

export function PluginPart({
  icon,
  mark,
  name,
  badge,
  kind,
  children,
}: {
  icon: DesktopIconName;
  /** A plugin's own image in the tile, drawn in place of the icon. */
  mark?: ReactNode;
  name: ReactNode;
  badge?: string | false | undefined;
  /** What the row stands for: Connector, Tool, Network. */
  kind?: string | undefined;
  /** `PluginPartLine`s. */
  children?: ReactNode;
}) {
  return (
    <li>
      <IconTile>{mark ?? <DesktopIcon name={icon} size={14} />}</IconTile>
      <div className="plugin-folder-part-text">
        <div className="plugin-folder-part-name">
          <div className="plugin-folder-part-title">
            <span className="min-w-0 wrap-anywhere">{name}</span>
            {badge && (
              <Badge variant="filled" size="sm">
                {badge}
              </Badge>
            )}
          </div>
          {kind && <span className="plugin-folder-part-kind">{kind}</span>}
        </div>
        {children}
      </div>
    </li>
  );
}

export function PluginPartLine({
  icon,
  children,
}: {
  icon: DesktopIconName;
  children: ReactNode;
}) {
  return (
    <div className="plugin-folder-part-line">
      <DesktopIcon name={icon} size={14} />
      <span className="min-w-0 wrap-anywhere">{children}</span>
    </div>
  );
}

export function CodeText({ children }: { children: string }) {
  return (
    <code className="cli-code wrap-anywhere whitespace-pre-wrap">
      {children}
    </code>
  );
}
