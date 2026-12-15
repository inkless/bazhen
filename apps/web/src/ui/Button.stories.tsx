import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { Button, type ButtonProps } from "./Button.tsx";

export default { title: "Button", component: Button } satisfies StoryMeta;

const VARIANTS: readonly NonNullable<ButtonProps["variant"]>[] = [
  "primary",
  "secondary",
  "quiet",
  "attention",
  "danger",
  "link",
];

export const Variants = () =>
  VARIANTS.map((variant) => (
    <Case key={variant} label={variant}>
      <Button variant={variant}>Start agent</Button>
    </Case>
  ));

export const Disabled = () =>
  VARIANTS.map((variant) => (
    <Case key={variant} label={variant}>
      <Button variant={variant} isDisabled>
        Start agent
      </Button>
    </Case>
  ));

export const WithIcon = () =>
  VARIANTS.map((variant) => (
    <Case key={variant} label={variant}>
      <Button variant={variant} icon="plus">
        Agent
      </Button>
    </Case>
  ));
