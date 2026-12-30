import { cn } from "cn";
import names from "@/assets/icons/icons.json";

const tones = {
  ready: "text-status-ready",
  muted: "text-muted-foreground",
} as const;

const drawings = import.meta.glob<string>("../../assets/icons/svg/*.svg", {
  eager: true,
  query: "?raw",
  import: "default",
});

export type DesktopIconName = keyof typeof names;

export function DesktopIcon({
  name,
  size = 16,
  tone,
  label,
  className,
  "data-icon": dataIcon,
}: {
  name: DesktopIconName;
  /** "inherit" leaves the size to the surrounding stylesheet. */
  size?: 12 | 13 | 14 | 15 | 16 | 18 | 20 | 24 | "inherit";
  tone?: keyof typeof tones;
  label?: string;
  className?: string;
  "data-icon"?: "inline-start" | "inline-end";
}) {
  const svg = drawings[`../../assets/icons/${names[name]}`];
  if (!svg) return null;

  // Inline the checked-in artwork so currentColor and the optical strokes stay intact.
  const artwork = svg.slice(svg.indexOf(">") + 1, svg.lastIndexOf("</svg>"));
  return (
    <svg
      className={tone ? cn(tones[tone], className) : className}
      data-icon={dataIcon}
      data-glyph={name}
      width={size === "inherit" ? 16 : undefined}
      height={size === "inherit" ? 16 : undefined}
      style={{
        ...(size !== "inherit" && { width: size, height: size }),
        flexShrink: 0,
      }}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.75}
      strokeLinecap="round"
      strokeLinejoin="round"
      focusable="false"
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      dangerouslySetInnerHTML={{ __html: artwork }}
    />
  );
}
