// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { DesignViewer } from "./DesignViewer";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  clearMocks();
});

const at = (hash: string) => ({ file: "index.html", query: "", hash });
const design = {
  screens: ["Bag", "Payment"].map((title) => ({
    id: title,
    title,
    width: 340,
    height: 648,
    destination: at(title),
  })),
  states: [
    {
      id: "declined",
      title: "Card declined",
      screen: "Payment",
      destination: at("declined"),
    },
  ],
  flows: [],
};
const secret = "a".repeat(64);
const session = {
  url: `http://127.0.0.1:4000/p/${secret}/index.html`,
  origin: "http://127.0.0.1:4000",
  token: secret,
  nonce: secret,
  linkNonce: secret,
  pages: ["index.html"],
};

describe("DesignViewer", () => {
  it("shows the ordinary preview and opens nothing without a usable list", async () => {
    const asked: string[] = [];
    mockIPC((command) => {
      asked.push(command);
      return { status: "none" };
    });
    render(
      <DesignViewer artifactId="a" versionId="v" fallback={<p>Plain</p>} />,
    );
    expect(await screen.findByText("Plain")).toBeVisible();
    expect(asked).toEqual(["artifact_design"]);
  });

  it("opens a state from the outline and keeps it through Focus", async () => {
    mockIPC((command) =>
      command === "artifact_design"
        ? { status: "ready", design }
        : command === "open_artifact_preview"
          ? session
          : null,
    );
    render(<DesignViewer artifactId="a" versionId="v" />);
    const outline = await screen.findByRole("navigation", {
      name: "Design outline",
    });
    fireEvent.click(
      screen.getByRole("button", { name: "Card declined", hidden: false }),
    );
    fireEvent.click(screen.getByRole("radio", { name: "Focus" }));
    expect(outline).toBeInTheDocument();
    expect(
      screen.getByRole("combobox", { name: "Screens and states" }),
    ).toHaveTextContent("Card declined");
  });
});
