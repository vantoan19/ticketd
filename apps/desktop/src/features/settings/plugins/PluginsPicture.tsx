import { HarnessMark } from "@/features/chats/HarnessMark";
import { GithubMark } from "@/features/settings/sources/GithubMark";
import { MapLink } from "@/features/settings/pictures";
import { Plug } from "@/features/settings/icons";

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

export function ConnectorMark({ id }: { id: string }) {
  if (id === "github") return <GithubMark />;
  if (id === "linear") return <LinearMark />;
  return <Plug size={18} />;
}
