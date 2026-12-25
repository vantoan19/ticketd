import { DesktopIcon } from "@/components/ui/desktop-icon";

/** The mark of something still on its way. */
export function Spin({ size = 16 }: { size?: 12 | 16 }) {
  return (
    <span className="attempt-spin motion-safe:animate-spin">
      <DesktopIcon name="LoaderCircle" size={size} />
    </span>
  );
}
