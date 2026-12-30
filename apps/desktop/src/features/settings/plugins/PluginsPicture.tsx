import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconTile } from "@/components/ui/icon-tile";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { GithubMark } from "@/features/settings/sources/GithubMark";
import { MapLink, type MapLinkState } from "@/features/settings/pictures";
import { Plug } from "@/features/settings/icons";
import "./plugins.css";

export function LinearMark() {
  return (
    <svg
      viewBox="0 0 24 24"
      width="18"
      height="18"
      fill="currentColor"
      aria-hidden="true"
    >
      <path d="M2.1 14.5l7.4 7.4a10.1 10.1 0 0 1-7.4-7.4Zm-.4-4.2 12 12c-.8.1-1.6.2-2.3.1L1.6 12.6c-.1-.7 0-1.5.1-2.3Zm.9-2.8 13.9 13.9c-.5.3-1 .5-1.6.7L1.9 9.1c.2-.6.4-1.1.7-1.6ZM12 1.6a10.4 10.4 0 0 1 5.6 19.2L3.2 6.4A10.4 10.4 0 0 1 12 1.6Z" />
    </svg>
  );
}

function NotionMark() {
  return (
    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
      <path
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
    <div className="settings-list">
      <div
        className="pic-hero"
        data-testid="plugins-picture"
        aria-hidden="true"
      >
        <span className="chain-node">
          <span className="chain-marks">
            <HarnessMark
              harness="claude-code"
              markId="claude-code"
              name="Claude Code"
              decorative
            />
            <HarnessMark
              harness="codex"
              markId="codex"
              name="Codex"
              decorative
            />
          </span>
          <small>Chat apps</small>
        </span>
        <MapLink state="on" />
        <span className="chain-node">
          <span className="chain-tile">
            <span className="plugins-picture-mark" />
          </span>
          <small>ticketd</small>
        </span>
        <MapLink state="off" />
        <span className="chain-node">
          <span className="chain-marks">
            <GithubMark />
            <LinearMark />
          </span>
          <small>Services</small>
        </span>
      </div>
    </div>
  );
}

export function ConnectorConnectionMarks({
  connectorId,
  state,
}: {
  connectorId: string;
  state: MapLinkState;
}) {
  return (
    <div
      className="plugins-connection-marks"
      data-testid="connector-connection-marks"
      aria-hidden="true"
    >
      <IconTile>
        <span className="plugins-picture-mark" />
      </IconTile>
      <MapLink
        state={state}
        badge={
          state === "on" ? <DesktopIcon name="Check" size={14} /> : undefined
        }
      />
      <IconTile>
        <ConnectorMark id={connectorId} />
      </IconTile>
    </div>
  );
}

export function ConnectorMark({ id }: { id: string }) {
  if (id === "github") return <GithubMark />;
  if (id === "linear") return <LinearMark />;
  if (id === "notion") return <NotionMark />;
  if (id === "atlassian") return <AtlassianMark />;
  return <Plug size={18} />;
}

function AtlassianMark() {
  return (
    <svg
      viewBox="-1.5 -1.5 27 27"
      width="18"
      height="18"
      fill="var(--color-status-unread)"
      aria-hidden="true"
    >
      <path d="M7.12 11.084a.683.683 0 00-1.16.126L.075 22.974a.703.703 0 00.63 1.018h8.19a.678.678 0 00.628-.388l1.772-3.658a.722.722 0 00.003-.624c-.92-1.902-2.224-5.547-4.178-8.238ZM11.434.386a15.515 15.515 0 00-.906 15.317l3.95 7.9a.703.703 0 00.628.388h8.19a.703.703 0 00.628-1.017L12.63.38a.664.664 0 00-1.196.006Z" />
    </svg>
  );
}
