import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { useLayoutEffect, useState } from "react";
import { StatusLineRegion } from "@/components/ui/status-line";
import { Projects } from "@/features/projects/Projects";
import type { Project } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";

const seed: Project[] = [
  {
    id: "desktop",
    name: "Desktop",
    remote: "git.example.test/studio/desktop",
    path: "/workspace/desktop",
    paths: [
      "/reviews/desktop/layout-and-keyboard-navigation",
      "/workspace/desktop",
    ],
  },
  {
    id: "docs",
    name: "Documentation",
    path: "/workspace/docs",
    paths: ["/workspace/docs"],
  },
  {
    id: "prototype",
    name: "Prototype",
    archived: true,
    path: "/archive/prototype",
    paths: ["/archive/prototype"],
  },
];

function ProjectLibrary() {
  const [projects, setProjects] = useState(seed);
  const [archived, setArchived] = useState(false);
  useLayoutEffect(() => {
    mockWindows("main");
    mockIPC((command, payload) => {
      const {
        projectId,
        id,
        archived: next,
      } = (payload ?? {}) as {
        projectId?: string;
        id?: string;
        archived?: boolean;
      };
      const project = projects.find((item) => item.id === (projectId ?? id));
      if (command === "list_projects") return projects;
      if (command === "project_instructions_summaries")
        return projects.map((item) => ({
          project_id: item.id,
          project_name: item.name,
          archived: !!item.archived,
          guide_mode: "none",
          guide_id: null,
          guide_title: null,
          has_trashed_guide: false,
          topic_count: 1,
          trashed_topic_count: 0,
        }));
      if (command === "project_instructions" && project)
        return {
          project_id: project.id,
          project_name: project.name,
          archived: !!project.archived,
          guide_mode: "none",
          guide_id: null,
          trashed_guide: null,
          effective_guide: null,
          topics: [
            {
              topic: "tickets",
              document: {
                id: project.id + "-tickets",
                heading: "Ticket instructions",
              },
              instruction_mode: "append",
              trashed: false,
              first_line:
                project.id === "prototype"
                  ? "Record the migration owner."
                  : "Include the revision and review steps.",
              workspace_has_instructions: true,
            },
          ],
        };
      if (command === "set_project_archived" && project && next !== undefined)
        return { project: { ...project, archived: next }, change: null };
      return bridgeDefault(command, id ? { id } : {});
    });
    return () => clearMocks();
  }, [projects]);
  return (
    <TestReads>
      <div className="flex h-dvh flex-col bg-surface">
        <StatusLineRegion>
          <Projects
            projects={projects}
            archived={archived}
            onArchivedChange={setArchived}
            loading={false}
            onChange={async () => {}}
            onProjectCommitted={(changed) =>
              setProjects((items) =>
                items.map((item) => (item.id === changed.id ? changed : item)),
              )
            }
          />
        </StatusLineRegion>
      </div>
    </TestReads>
  );
}

const meta = {
  title: "Product Examples/Projects",
  component: ProjectLibrary,
  tags: ["autodocs"],
  parameters: {
    layout: "fullscreen",
    docs: {
      story: { inline: false, height: "560px" },
      description: {
        component: [
          "Expand Desktop to read its saved repository address and compare its local checkouts. The First checkout label identifies the original folder even if another path sorts before it. Tab into the checkout controls to reveal the actions for that path.",
          "Switch to Archived and expand Prototype to inspect the retained instructions. An archived project keeps this context read-only until reactivation. The example uses synthetic folders.",
          "[Projects source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/projects/Projects.tsx) · [Project instructions](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/instructions/ProjectInstructionsEditor.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof ProjectLibrary>;
export default meta;
export const Checkouts: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-projects",
    "intent-inspect-project",
    "intent-checkouts",
    "intent-archived-project",
  ],
};
