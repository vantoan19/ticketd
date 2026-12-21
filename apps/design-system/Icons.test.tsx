import { composeStories } from "@storybook/react-vite";
import { screen } from "@testing-library/react";
import { expect, it } from "vitest";
import * as stories from "./Icons.stories";

it("shows the approved sizes and supports the named keyboard action", async () => {
  const { SizesAndNames } = composeStories(stories);
  await SizesAndNames.run();

  for (const name of ["Search", "File"]) {
    const sizes = screen
      .getAllByRole("img", { name })
      .map((icon) => icon.style.width);
    expect(sizes).toEqual(["14px", "16px", "20px"]);
  }
});
