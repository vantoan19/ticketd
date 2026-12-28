import type { CSSProperties, ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { SyncProvider } from "@/lib/sync-api";
import "./pictures.css";

/*
 * The pictures of Settings. Each is decorative: the words beside it say the same.
 * They are drawn from tokens (pictures.css), so light and dark follow the app.
 */

export type MapLinkState = "off" | "on" | "out" | "in" | "broken";

/** A dashed or solid line joining two nodes in a Settings diagram. */
export function MapLink({
  state,
  moved,
  badge,
  className,
}: {
  state: MapLinkState;
  moved?: number | undefined;
  badge?: ReactNode;
  className?: string | undefined;
}) {
  return (
    <span
      className={className ? `map-link ${className}` : "map-link"}
      data-state={state}
      style={
        moved !== undefined
          ? ({ "--moved": moved } as CSSProperties)
          : undefined
      }
      aria-hidden="true"
    >
      <span className="map-link-track" />
      {badge}
    </span>
  );
}

/** Google Drive's and S3's marks, in the ink of the text around them, like the other marks. */
export function StorageMark({
  provider,
  size = 20,
}: {
  provider: SyncProvider;
  size?: number;
}) {
  return provider === "google_drive" ? (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="currentColor"
      aria-hidden="true"
    >
      <path d="M12.01 1.485c-2.082 0-3.754.02-3.743.047.01.02 1.708 3.001 3.774 6.62l3.76 6.574h3.76c2.081 0 3.753-.02 3.742-.047-.005-.02-1.708-3.001-3.775-6.62l-3.76-6.574zm-4.76 1.73a789.828 789.861 0 0 0-3.63 6.319L0 15.868l1.89 3.298 1.885 3.297 3.62-6.335 3.618-6.33-1.88-3.287C8.1 4.704 7.255 3.22 7.25 3.214zm2.259 12.653-.203.348c-.114.198-.96 1.672-1.88 3.287a423.93 423.948 0 0 1-1.698 2.97c-.01.026 3.24.042 7.222.042h7.244l1.796-3.157c.992-1.734 1.85-3.23 1.906-3.323l.104-.167h-7.249z" />
    </svg>
  ) : (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={1.75}
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <ellipse cx="12" cy="5.5" rx="8" ry="2.75" />
      <path d="M4 5.500 6.200 19c.2 1.200 2.700 2.250 5.800 2.250S17.600 20.200 17.800 19L20 5.500" />
    </svg>
  );
}

/** A computer with a small Board on its screen; `empty` before a Workspace is on it. */
export function Screen({
  empty = false,
  className,
}: {
  empty?: boolean;
  className?: string | undefined;
}) {
  return (
    <svg
      viewBox="0 0 96 64"
      className={className ? `pic-screen ${className}` : "pic-screen"}
      data-empty={empty || undefined}
      aria-hidden="true"
    >
      <rect
        className="pic-body"
        x="10.5"
        y="1.5"
        width="75"
        height="50"
        rx="5"
      />
      <path className="pic-foot" d="M3 56.500h90c0 3-2 5-5 5H8c-3 0-5-2-5-5Z" />
      <g className="pic-board">
        <path className="pic-hair" d="M29.500 2v49" />
        {[9, 15, 20, 25].map((y, i) => (
          <rect
            key={y}
            className={i ? "pic-mid" : "pic-ink"}
            x="15"
            y={y}
            width={i ? 8 : 10}
            height="2"
            rx="1"
          />
        ))}
        {[0, 1, 2].map((lane) => (
          <g key={lane}>
            <rect
              className="pic-tray"
              x={33 + lane * 17}
              y="7"
              width="14.500"
              height="39"
              rx="2"
            />
            <rect
              className="pic-ink"
              x={35 + lane * 17}
              y="10"
              width="7"
              height="2"
              rx="1"
            />
            {Array.from({ length: 3 - lane }, (_, card) => (
              <rect
                key={card}
                className="pic-card"
                x={35 + lane * 17}
                y={15 + card * 10}
                width="10.500"
                height="7.500"
                rx="1.500"
              />
            ))}
          </g>
        ))}
      </g>
    </svg>
  );
}

const bar = (
  className: string,
  x: number,
  y: number,
  width: number,
  height = 3,
) => (
  <rect
    className={className}
    x={x}
    y={y}
    width={width}
    height={height}
    rx={height / 2}
  />
);

/** A small window: its bar, then what `children` draw in 0..160 × 0..90. */
function Windowed({ children, name }: { children: ReactNode; name: string }) {
  return (
    <span className="pic-stage" data-picture={name} aria-hidden="true">
      <svg viewBox="0 0 160 90" className="pic-window">
        {children}
      </svg>
    </span>
  );
}

const frame = (x: number, y: number, width: number, height: number) => (
  <g>
    <rect
      className="pic-body"
      x={x + 0.5}
      y={y + 0.5}
      width={width - 1}
      height={height - 1}
      rx="5"
    />
    <path className="pic-hair" d={`M${x + 1} ${y + 11.5}h${width - 2}`} />
    {[0, 1, 2].map((dot) => (
      <circle
        key={dot}
        className="pic-mid"
        cx={x + 7 + dot * 5}
        cy={y + 6}
        r="1.250"
      />
    ))}
  </g>
);

const globe = (x: number, y: number, r: number) => (
  <g className="pic-globe">
    <circle cx={x} cy={y} r={r} />
    <ellipse cx={x} cy={y} rx={r * 0.42} ry={r} />
    <path d={`M${x - r} ${y}h${r * 2}`} />
  </g>
);

/** Where a link opens: a question first, a tab in ticketd, or the person's own browser. */
export function LinkPicture({
  opens,
}: {
  opens: "ask" | "in-app" | "external";
}) {
  return (
    <Windowed name="link">
      {opens === "external" ? (
        <>
          {frame(4, 4, 92, 66)}
          {bar("pic-ink", 14, 24, 34)}
          {bar("pic-mid", 14, 33, 60)}
          {bar("pic-link", 14, 42, 40)}
          {bar("pic-mid", 14, 51, 52)}
          {frame(66, 24, 90, 62)}
          {globe(111, 61, 13)}
        </>
      ) : (
        <>
          {frame(4, 4, 152, 82)}
          {bar("pic-ink", 14, 25, 34)}
          {bar("pic-mid", 14, 35, 54)}
          {bar("pic-link", 14, 45, 40)}
          {bar("pic-mid", 14, 55, 48)}
          {bar("pic-mid", 14, 65, 30)}
          {opens === "in-app" ? (
            <>
              <rect
                className="pic-tray"
                x="80"
                y="16"
                width="75"
                height="69.500"
                rx="3"
              />
              <path className="pic-hair" d="M79.500 16v69" />
              {globe(118, 51, 13)}
            </>
          ) : (
            <>
              <rect
                className="pic-pop"
                x="50"
                y="40"
                width="86"
                height="38"
                rx="5"
              />
              {bar("pic-ink", 58, 47, 40)}
              <rect
                className="pic-choice"
                x="58"
                y="58"
                width="32"
                height="12"
                rx="3"
              />
              <rect
                className="pic-primary"
                x="95"
                y="58"
                width="33"
                height="12"
                rx="3"
              />
            </>
          )}
        </>
      )}
    </Windowed>
  );
}

/** Agents, the ticketd command, this Workspace: solid where it works, dashed where it is not set up yet. */
export function AgentChain({
  agents,
  skill,
  command,
}: {
  agents: { id: string; name: string }[];
  skill: boolean;
  command: boolean;
}) {
  return (
    <div className="pic-hero" data-picture="chain" aria-hidden="true">
      <span className="chain-node">
        <span className="chain-marks">
          {agents.slice(0, 4).map(({ id, name }) => (
            <HarnessMark
              key={id}
              harness={id}
              markId={id}
              name={name}
              decorative
            />
          ))}
        </span>
        <small>{agents.length === 1 ? agents[0]?.name : "Your agents"}</small>
      </span>
      <MapLink state={skill ? "on" : "off"} />
      <span className="chain-node">
        <span className="chain-tile" data-missing={!command || undefined}>
          <DesktopIcon name="Terminal" size={20} />
        </span>
        <small>ticketd command</small>
      </span>
      <MapLink state={command ? "on" : "off"} />
      <span className="chain-node">
        <Screen />
        <small>This Workspace</small>
      </span>
    </div>
  );
}
