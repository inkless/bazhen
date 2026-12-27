import { IconButton, type IconButtonProps } from "./Button.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "IconButton", component: IconButton } satisfies StoryMeta;

const VARIANTS: readonly NonNullable<IconButtonProps["variant"]>[] = ["quiet", "secondary"];

export const Variants = () =>
  VARIANTS.map((variant) => (
    <Case key={variant} label={variant}>
      <IconButton variant={variant} icon="x" aria-label="Close" />
      <IconButton variant={variant} icon="ellipsis" aria-label="More actions" />
    </Case>
  ));

export const Small = () =>
  VARIANTS.map((variant) => (
    <Case key={variant} label={variant}>
      <IconButton variant={variant} size="sm" icon="x" aria-label="Close" />
      <IconButton variant={variant} size="sm" icon="ellipsis" aria-label="More actions" />
    </Case>
  ));

export const Disabled = () =>
  VARIANTS.map((variant) => (
    <Case key={variant} label={variant}>
      <IconButton variant={variant} icon="x" aria-label="Close" isDisabled />
    </Case>
  ));
