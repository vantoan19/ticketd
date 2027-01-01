import {
  useContext,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import type { PluginLogo } from "@/lib/api/plugin-folders";
import { useDarkTheme } from "@/lib/preferences";
import { ConnectorLogosContext } from "./connector-logos";
import { IconTile } from "@/components/ui/icon-tile";
import { DrawnPath } from "@/components/ui/motion";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { GithubMark } from "@/features/settings/sources/GithubMark";
import { Plug } from "@/features/settings/icons";
import atlassianMark from "./atlassian-mark.svg";
import linearMark from "./linear-mark.svg";
import "./plugins.css";

function ServiceBrandMark({ src }: { src: string }) {
  return (
    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
      <image href={src} width="24" height="24" />
    </svg>
  );
}

export function LinearMark() {
  return <ServiceBrandMark src={linearMark} />;
}

function NotionMark() {
  return (
    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
      <path
        className="plugins-notion-face"
        fill="var(--card)"
        d="m2.6 2.9 14.7-1.2 4.9 3.4.4 17.2-15.8 1-3.9-5z"
      />
      <path
        fill="currentColor"
        d="M4.459 4.208c.746.606 1.026.56 2.428.466l13.215-.793c.28 0 .047-.28-.046-.326L17.86 1.968c-.42-.326-.981-.7-2.055-.607L3.01 2.295c-.466.046-.56.28-.374.466zm.793 3.08v13.904c0 .747.373 1.027 1.214.98l14.523-.84c.841-.046.935-.56.935-1.167V6.354c0-.606-.233-.933-.748-.887l-15.177.887c-.56.047-.747.327-.747.933zm14.337.745c.093.42 0 .84-.42.888l-.7.14v10.264c-.608.327-1.168.514-1.635.514-.748 0-.935-.234-1.495-.933l-4.577-7.186v6.952L12.21 19s0 .84-1.168.84l-3.222.186c-.093-.186 0-.653.327-.746l.84-.233V9.854L7.822 9.76c-.094-.42.14-1.026.793-1.073l3.456-.233 4.764 7.279v-6.44l-1.215-.139c-.093-.514.28-.887.747-.933zM1.936 1.035l13.31-.98c1.634-.14 2.055-.047 3.082.7l4.249 2.986c.7.513.934.653.934 1.213v16.378c0 1.026-.373 1.634-1.68 1.726l-15.458.934c-.98.047-1.448-.093-1.962-.747l-3.129-4.06c-.56-.747-.793-1.306-.793-1.96V2.667c0-.839.374-1.54 1.447-1.632z"
      />
    </svg>
  );
}

export function PluginsPicture() {
  return (
    <div
      className="plugin-directory-picture"
      data-testid="plugins-picture"
      role="img"
      aria-label="Chat apps like Claude Code and Codex use ticketd to reach services like Jira and Linear."
    >
      <span className="plugin-directory-picture-group" aria-hidden="true">
        <IconTile>
          <HarnessMark
            harness="claude-code"
            markId="claude-code"
            name="Claude Code"
            decorative
          />
        </IconTile>
        <IconTile>
          <HarnessMark harness="codex" markId="codex" name="Codex" decorative />
        </IconTile>
      </span>
      <PluginPictureDots />
      <IconTile>
        <span className="plugins-picture-mark" />
      </IconTile>
      <PluginPictureDots />
      <span className="plugin-directory-picture-group" aria-hidden="true">
        <IconTile>
          <ConnectorMark id="atlassian" />
        </IconTile>
        <IconTile>
          <ConnectorMark id="linear" />
        </IconTile>
      </span>
    </div>
  );
}

function PluginPictureDots() {
  return (
    <span className="plugin-directory-picture-dots" aria-hidden="true">
      {Array.from({ length: 5 }, (_, index) => (
        <span key={index} />
      ))}
    </span>
  );
}

export function ConnectorConnectionMarks({
  connectorId,
  state,
}: {
  connectorId: string;
  state: "off" | "out" | "on" | "broken";
}) {
  return (
    <div
      className="plugins-connection-marks"
      data-testid="connector-connection-marks"
      data-state={state}
      aria-hidden="true"
    >
      <span className="plugins-connection-marks-tile">
        <span className="plugins-picture-mark" />
      </span>
      <span className="plugins-connection-marks-link">
        {Array.from({ length: 7 }, (_, index) => (
          <span
            key={index}
            className="plugins-connection-marks-dot"
            style={{ "--enter-step": index } as CSSProperties}
          />
        ))}
        {(state === "on" || state === "broken") && (
          <svg
            key={state}
            className="plugins-connection-marks-result"
            width="16"
            height="16"
            viewBox="0 0 16 16"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <DrawnPath
              d={
                state === "on"
                  ? "M2.5 8.5 6.2 12.2 13.5 4.5"
                  : "M4 4l8 8M12 4l-8 8"
              }
            />
          </svg>
        )}
      </span>
      <span className="plugins-connection-marks-tile">
        <ConnectorMark id={connectorId} />
      </span>
    </div>
  );
}

/**
 * A plugin's own image, drawn only as an image so nothing in a file can run.
 * Without one, or when it will not load, the icon the plugin has today stays.
 */
export function LogoMark({
  logo,
  fallback,
  size,
}: {
  logo: PluginLogo | null | undefined;
  fallback: ReactNode;
  /** Where the tile around it does not already size an icon. */
  size?: number;
}) {
  const dark = useDarkTheme();
  const [broken, setBroken] = useState<string | null>(null);
  const src = (dark && logo?.dark) || logo?.light;
  if (!src || broken === src) return fallback;
  return (
    <svg
      viewBox="0 0 24 24"
      width="18"
      height="18"
      aria-hidden="true"
      {...(size && { style: { width: size, height: size } })}
    >
      <image href={src} width="24" height="24" onError={() => setBroken(src)} />
    </svg>
  );
}

/** A connector's mark: its service's own, or a plugin's logo for a `plugin:` id. */
export function ConnectorMark({
  id,
  logo,
}: {
  id: string;
  logo?: PluginLogo | null | undefined;
}) {
  const known = useContext(ConnectorLogosContext);
  if (id.startsWith("plugin:"))
    return (
      <LogoMark
        logo={logo === undefined ? known.get(id) : logo}
        fallback={<Plug size={18} />}
      />
    );
  if (id === "github") return <GithubMark />;
  if (id === "linear") return <LinearMark />;
  if (id === "notion") return <NotionMark />;
  if (id === "atlassian") return <ServiceBrandMark src={atlassianMark} />;
  return <Plug size={18} />;
}
