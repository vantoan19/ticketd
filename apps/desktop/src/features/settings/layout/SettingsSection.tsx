import { useId, type ReactNode, type Ref } from "react";
import { cn } from "cn";
import { SectionHeader } from "@/components/ui/section-header";
import "./settings-layout.css";

/**
 * A titled group on a Settings page: a level 2 heading row with an optional
 * caption and actions (Check again, Refresh now, a status label), then the
 * content, usually a `SettingsList`.
 */
export function SettingsSection({
  title,
  level = 2,
  caption,
  headingDetails,
  actions,
  focusTarget,
  headingRef,
  className,
  children,
  ...sectionProps
}: {
  title: ReactNode;
  /** A group nested inside another section uses a deeper heading level. */
  level?: 2 | 3 | 4;
  /** A muted line under the title. */
  caption?: ReactNode;
  /** Controls at the end of the heading row. */
  actions?: ReactNode;
  headingDetails?: ReactNode;
  /** A step of a flow: when its button goes away, focus lands on this heading. */
  focusTarget?: boolean;
  headingRef?: Ref<HTMLHeadingElement>;
  className?: string;
  children: ReactNode;
} & Pick<
  React.ComponentProps<"section">,
  "onDragOver" | "onDragLeave" | "onDrop"
>) {
  const titleId = useId();
  return (
    <section
      {...sectionProps}
      className={cn("settings-section", className)}
      aria-labelledby={titleId}
    >
      <SectionHeader
        level={level}
        variant="settings"
        titleId={titleId}
        title={title}
        caption={caption}
        actions={actions}
        headingRef={headingRef}
        {...(focusTarget && { focusTarget })}
      >
        {headingDetails}
      </SectionHeader>
      {children}
    </section>
  );
}
