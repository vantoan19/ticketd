import type { Meta, StoryObj } from "@storybook/react-vite";

import { BookOpen, Inbox, Ticket } from "lucide-react";
import { useState } from "react";
import { Separator } from "./separator";
import {
  Sidebar,
  SidebarContent,
  SidebarGroup,
  SidebarGroupLabel,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarProvider,
} from "./sidebar";

const destinations = [
  ["Inbox", Inbox],
  ["Tickets", Ticket],
  ["Documents", BookOpen],
] as const;

function WorkspaceNavigation({ variant }: { variant: "default" | "outline" }) {
  const [active, setActive] = useState("Tickets");
  return (
    <SidebarProvider className="min-h-0">
      <Sidebar collapsible="none">
        <SidebarContent className="sidebar-body">
          <SidebarGroup>
            <SidebarGroupLabel>Workspace</SidebarGroupLabel>
            <nav className="sidebar-nav" aria-label="Workspace">
              <SidebarMenu>
                {destinations.map(([name, Icon]) => (
                  <SidebarMenuItem key={name}>
                    <SidebarMenuButton
                      variant={variant}
                      isActive={active === name}
                      onClick={() => setActive(name)}
                    >
                      <Icon aria-hidden />
                      <span>{name}</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                ))}
              </SidebarMenu>
            </nav>
          </SidebarGroup>
          <Separator />
          <p className="px-4 pb-4" role="status">
            Viewing {active}
          </p>
        </SidebarContent>
      </Sidebar>
    </SidebarProvider>
  );
}

const meta = {
  title: "Components/Navigation/Sidebar",
  component: WorkspaceNavigation,
  tags: ["autodocs"],
  args: { variant: "default" },
  argTypes: {
    variant: { control: "inline-radio", options: ["default", "outline"] },
  },
  parameters: {
    docs: {
      description: {
        component: [
          "Use SidebarMenu inside a labelled navigation region for places that stay visible. Choose a pane header for actions local to one view. SidebarProvider owns the rail, and this example keeps it open inside the preview.",
          "Tab between destinations and activate one with Enter or Space. Set isActive only on the current page so assistive technology announces it. Use a decorative Separator between groups, never as their only label.",
          "[Sidebar source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/sidebar.tsx) · [Separator](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/separator.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof WorkspaceNavigation>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Destinations: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-sidebar",
    "intent-separator",
    "intent-workspace-navigation",
  ],
};
export const Outline: Story = { args: { variant: "outline" } };
