import * as React from "react";
import { cn } from "cn";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "./sheet";

const SIDEBAR_WIDTH_MOBILE = "18rem";

/** Lazy mobile-only Sheet wrapper used internally by `Sidebar` at narrow widths. */
export function MobileSidebarSheet({
  openMobile,
  setOpenMobile,
  side,
  closeOnAction,
  mobileSheetTitle = "Navigation",
  mobileSheetDescription = "Navigation",
  className,
  children,
  ...props
}: React.ComponentProps<"div"> & {
  openMobile: boolean;
  setOpenMobile: (open: boolean) => void;
  side: "left" | "right";
  closeOnAction: boolean;
  mobileSheetTitle?: string | undefined;
  mobileSheetDescription?: string | undefined;
}) {
  const contentProps: React.ComponentProps<typeof SheetContent> &
    Record<`data-${string}`, string> = {
    "data-sidebar": "sidebar",
    "data-slot": "sidebar",
    "data-mobile": "true",
    onClick: (event: React.MouseEvent<HTMLDivElement>) => {
      if (!closeOnAction || !(event.target instanceof Element)) return;
      const button = event.target.closest("button");
      // Nested popups can keep the sheet open and opt back in for navigation.
      const action = button?.closest("[data-sidebar-dismiss]");
      if (button && action?.getAttribute("data-sidebar-dismiss") !== "false") {
        setOpenMobile(false);
      }
    },
    size: "nav",
    className: cn("w-(--sidebar-width) [&>button]:hidden", className),
    style: {
      "--sidebar-width": SIDEBAR_WIDTH_MOBILE,
    } as React.CSSProperties,
    side,
  };
  return React.createElement(
    Sheet,
    { open: openMobile, onOpenChange: setOpenMobile, ...props },
    React.createElement(
      SheetContent,
      contentProps,
      React.createElement(
        SheetHeader,
        { className: "sr-only" },
        React.createElement(SheetTitle, null, mobileSheetTitle),
        React.createElement(SheetDescription, null, mobileSheetDescription),
      ),
      React.createElement(
        "div",
        {
          className:
            "flex h-full w-full flex-col bg-sidebar text-sidebar-foreground",
        },
        children,
      ),
    ),
  );
}
