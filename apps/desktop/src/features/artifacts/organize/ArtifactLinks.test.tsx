// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useContext } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { ArtifactNavigation } from "@/features/documents/navigation";
import { ArtifactLinks, type ArtifactDestination } from "./ArtifactLinks";

afterEach(() => {
  cleanup();
  clearMocks();
});

function Link() {
  const open = useContext(ArtifactNavigation);
  return (
    <button onClick={() => open?.("ticketd://artifact/w/a~v2")}>Follow</button>
  );
}

async function follow(resolution: object) {
  mockIPC((command) =>
    command === "resolve_artifact_link"
      ? {
          title: "Weekly review",
          current_version_id: "v3",
          resolution: {
            artifact_id: "a",
            pinned_version_id: "v2",
            ...resolution,
          },
        }
      : undefined,
  );
  const user = userEvent.setup();
  const onOpen = vi.fn<(destination: ArtifactDestination) => void>();
  render(
    <ArtifactLinks onOpen={onOpen}>
      <Link />
    </ArtifactLinks>,
  );
  await user.click(screen.getByRole("button", { name: "Follow" }));
  return { user, onOpen };
}

test("a pinned link opens its version at the slide it names", async () => {
  const place = { kind: "slide", number: 3, id: 258 };
  const { onOpen } = await follow({
    target: { state: "version", version_id: "v2", number: 2 },
    place,
  });
  await vi.waitFor(() =>
    expect(onOpen).toHaveBeenCalledWith({
      id: "a",
      version: "v2",
      entry: place,
    }),
  );
});

test("competing versions wait for a person to choose one", async () => {
  const { user, onOpen } = await follow({
    target: {
      state: "unresolved",
      candidates: [
        { version_id: "v3a", number: 3 },
        { version_id: "v3b", number: 3 },
      ],
    },
  });
  expect(await screen.findAllByRole("radio")).toHaveLength(2);
  expect(onOpen).not.toHaveBeenCalled();
  await user.click(screen.getByRole("radio", { name: "v3 · save 2" }));
  await user.click(screen.getByRole("button", { name: "Open version" }));
  expect(onOpen).toHaveBeenCalledWith({ id: "a", version: "v3b" });
});

test("a cleaned up version keeps its number and offers current", async () => {
  const { user, onOpen } = await follow({
    target: { state: "released", version_id: "v2", number: 2 },
  });
  expect(await screen.findByText(/contents of v2 .* cleaned up/)).toBeTruthy();
  await user.click(
    screen.getByRole("button", { name: "Open current version" }),
  );
  expect(onOpen).toHaveBeenCalledWith({ id: "a", version: null });
});
