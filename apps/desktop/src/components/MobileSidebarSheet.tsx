import * as React from "react";
import { cn } from "cn";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";

const SIDEBAR_WIDTH_MOBILE = "18rem";

export function MobileSidebarSheet({
  openMobile,
  setOpenMobile,
  side,
  closeOnAction,
  mobileSheetTitle = "Navigation",
  mobileSheetDescription = "Workspace views, projects, and Plans.",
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
  return (
    <Sheet open={openMobile} onOpenChange={setOpenMobile} {...props}>
      <SheetContent
        data-sidebar="sidebar"
        data-slot="sidebar"
        data-mobile="true"
        onClick={(event) => {
          if (!closeOnAction || !(event.target instanceof Element)) return;
          const button = event.target.closest("button");
          // Nested popups can keep the sheet open and opt back in for navigation.
          const action = button?.closest("[data-sidebar-dismiss]");
          if (
            button &&
            action?.getAttribute("data-sidebar-dismiss") !== "false"
          ) {
            setOpenMobile(false);
          }
        }}
        size="nav"
        className={cn("w-(--sidebar-width) [&>button]:hidden", className)}
        style={
          {
            "--sidebar-width": SIDEBAR_WIDTH_MOBILE,
          } as React.CSSProperties
        }
        side={side}
      >
        <SheetHeader className="sr-only">
          <SheetTitle>{mobileSheetTitle}</SheetTitle>
          <SheetDescription>{mobileSheetDescription}</SheetDescription>
        </SheetHeader>
        <div className="flex h-full w-full flex-col bg-sidebar text-sidebar-foreground">
          {children}
        </div>
      </SheetContent>
    </Sheet>
  );
}
