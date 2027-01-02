import type { ReactNode } from "react";
import { faceOf, type FaceKey } from "@/features/agents/faces";
import "@/features/agents/agent-face.css";

const ART: Record<FaceKey, { tint: string; art: ReactNode }> = {
  owl: {
    tint: "purple",
    art: (
      <>
        <path
          d="M9 22C7 15 8 8 9 6c5 2 9 4 13 8 7-2.6 14-2.6 20 0 4-4 8-6 13-8 1 4 2 11 0 17 3 5 3 12 2 17-1 11-11 17-25 17S8 51 7 40c-1-7-1-12 2-18Z"
          fill="var(--tag-purple-solid)"
        />
        <path
          d="M13 12l6 5-5 3zm38 0-6 5 5 3Z"
          fill="var(--tag-solid-foreground)"
          opacity=".55"
        />
        <path
          d="M11 28q10-16 21-4 11-12 21 4l-3 13c-5 8-12 10-18 11-7-1-14-4-18-11Z"
          fill="var(--tag-solid-foreground)"
        />
        <path d="m27 39 5-3 5 3-5 6Z" fill="var(--tag-orange-solid)" />
        <g stroke="var(--tag-purple-solid)" strokeWidth={2.35}>
          <circle r="11" cx="21" cy="32" />
          <circle r="11" cx="43" cy="32" />
        </g>
        <ellipse
          cx="22"
          cy="32"
          rx="3.4"
          ry="4.9"
          fill="var(--tag-purple-solid)"
        />
        <circle cx="23" cy="30.4" r="1.25" fill="var(--tag-solid-foreground)" />
        <ellipse
          cx="42"
          cy="32"
          rx="3.4"
          ry="4.9"
          fill="var(--tag-purple-solid)"
        />
        <circle cx="43" cy="30.4" r="1.25" fill="var(--tag-solid-foreground)" />
        <path
          d="M20 49l3 2 3-2m3 3 3 2 3-2m3-3 3 2 3-2"
          stroke="var(--tag-solid-foreground)"
          strokeLinecap="round"
          opacity=".65"
        />
      </>
    ),
  },
  whale: {
    tint: "teal",
    art: (
      <>
        <path
          d="M6 34C6 20 16 13 28 13c13 0 18 7 19 20 5-1 7-4 10-8 3 3 3 7 0 11 4 3 5 7 4 11-6-1-11-3-14-6C37 58 6 55 6 34"
          fill="var(--tag-teal-solid)"
        />
        <path
          d="M12 38q13 14 32 0c-6 13-25 15-32 0"
          fill="var(--tag-solid-foreground)"
        />
        <path
          d="M23 13Q20 6 15 7m9 6q4-9 10-8"
          stroke="var(--tag-teal-solid)"
          strokeLinecap="round"
          strokeWidth={3.2}
        />
        <circle cx="17" cy="31" r="2.8" fill="var(--tag-solid-foreground)" />
        <circle cx="34" cy="31" r="2.8" fill="var(--tag-solid-foreground)" />
        <path
          d="M23 35q3 3 6 0"
          stroke="var(--tag-solid-foreground)"
          strokeLinecap="round"
        />
      </>
    ),
  },
  fox: {
    tint: "orange",
    art: (
      <>
        <path
          d="M9 26 7 6q12 2 17 11a35 35 0 0 1 16 0Q46 8 57 6l-2 20 6 11q-6 14-29 20Q9 51 3 37Z"
          fill="var(--tag-orange-solid)"
        />
        <path
          d="m12 13 9 8-7 4zm40 0-9 8 7 4zM6 36q18-3 26 9 8-12 26-9-6 13-26 18Q12 49 6 36"
          fill="var(--tag-solid-foreground)"
        />
        <g fill="var(--tag-solid-foreground)">
          <circle cx="21" cy="31.5" r="2.8" />
          <circle cx="43" cy="31.5" r="2.8" />
        </g>
        <path d="M27 44q5-2 10 0l-5 5Z" fill="var(--tag-orange-solid)" />
      </>
    ),
  },
  ghost: {
    tint: "green",
    art: (
      <>
        <path
          d="M6 34q2-21 26-21t26 21v20l-9-6-9 7-8-7-8 7-9-7-9 6Z"
          fill="var(--tag-green-solid)"
        />
        <rect
          x="13"
          y="23"
          width="38"
          height="20"
          rx="10"
          fill="var(--tag-solid-foreground)"
        />
        <ellipse
          cx="24"
          cy="33"
          rx="3.4"
          ry="4.9"
          fill="var(--tag-green-solid)"
        />
        <circle cx="25" cy="31.4" r="1.25" fill="var(--tag-solid-foreground)" />
        <ellipse
          cx="40"
          cy="33"
          rx="3.4"
          ry="4.9"
          fill="var(--tag-green-solid)"
        />
        <circle cx="41" cy="31.4" r="1.25" fill="var(--tag-solid-foreground)" />
      </>
    ),
  },
  cat: {
    tint: "yellow",
    art: (
      <>
        <path
          d="M8 30V8l16 10a34 34 0 0 1 16 0L56 8v22q10 24-24 24T8 30"
          fill="var(--tag-yellow-solid)"
        />
        <g
          stroke="var(--tag-solid-foreground)"
          strokeLinecap="round"
          strokeWidth={3}
        >
          <path d="M17 34q4-6 8 0m14 0q4-6 8 0m-20 8q5 5 10 0" />
        </g>
      </>
    ),
  },
};

/** An Agent's drawn face. Decorative: the Agent's name always stands beside it. */
export function AgentFace({
  agent,
  size = 24,
  tinted = true,
}: {
  agent: { id: string; avatar: string };
  size?: 18 | 20 | 24 | 28 | 36 | 48 | 64;
  /** False where the surface under the face gives it its own ground. */
  tinted?: boolean;
}) {
  const key = faceOf(agent);
  const face = key && ART[key];
  return (
    <span
      className="agent-face"
      data-size={size}
      data-face={key ?? "own"}
      style={
        face && tinted
          ? { backgroundColor: `var(--face-${face.tint})` }
          : undefined
      }
      aria-hidden="true"
    >
      {face ? (
        <svg viewBox="0 0 64 64" fill="none" focusable="false">
          {face.art}
        </svg>
      ) : (
        agent.avatar
      )}
    </span>
  );
}
