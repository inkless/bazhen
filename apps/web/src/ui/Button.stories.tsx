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

export const WithKbd = () => (
  <>
    {(["primary", "secondary", "quiet", "attention", "danger"] as const).map((variant) => (
      <Case key={variant} label={variant}>
        <Button variant={variant} kbd="mod+k">
          Search
        </Button>
      </Case>
    ))}
    {/* Mod stands for Control and Shift here, so mod+shift is a chord an app refuses. */}
    <Case label="refused chord">
      <Button kbd="mod+shift+w">Close shell</Button>
    </Case>
  </>
);
