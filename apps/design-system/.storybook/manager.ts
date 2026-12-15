import { addons } from "storybook/manager-api";
import { create } from "storybook/theming";

addons.setConfig({
  theme: create({
    base: "light",
    brandTitle: "ticketd Design System",
    brandUrl: "./?path=/docs/overview--docs",
    brandTarget: "_self",
  }),
});
