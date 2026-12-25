// @vitest-environment jsdom
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { lonePictureCount, splitGallery } from "./update-clamp";
import { UpdatePictures } from "./UpdatePictures";

it("counts pictures that stand on their own line", () => {
  const picture = "![Bag](ticketd://attachment/a)";
  expect(lonePictureCount(`Text\n\n${picture}\n\n${picture}`)).toBe(2);
  expect(lonePictureCount(`See ${picture} here`)).toBe(0);
});

it("takes the text above the pictures apart so that it can clamp", () => {
  const picture = "![Bag](ticketd://attachment/a)";
  expect(splitGallery(`A report\n\n${picture}\n\n${picture}`)).toEqual({
    text: "A report",
    gallery: `${picture}\n\n${picture}`,
  });
  expect(splitGallery(`${picture}\n\nMore text`)).toBeNull();
});

it("opens the pictures past the first two rows on request", async () => {
  const { container } = render(
    <UpdatePictures count={21}>
      <p>text</p>
    </UpdatePictures>,
  );
  const note = container.firstElementChild;
  expect(note?.getAttribute("data-pictures")).toBe("first");
  await userEvent.click(
    screen.getByRole("button", { name: "Show 13 more pictures" }),
  );
  expect(note?.getAttribute("data-pictures")).toBe("all");
});
