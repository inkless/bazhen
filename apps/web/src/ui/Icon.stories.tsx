import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { Icon } from "./Icon.tsx";
import { ICONS, type IconName } from "./icons.generated.tsx";

export default { title: "Icon", component: Icon } satisfies StoryMeta;

const isIconName = (name: string): name is IconName => name in ICONS;
const NAMES = Object.keys(ICONS).filter(isIconName);

export const Every = () =>
  NAMES.map((name) => (
    <Case key={name} label={name}>
      <Icon name={name} size="md" />
      <Icon name={name} size="sm" />
    </Case>
  ));

export const Labelled = () => (
  <Case label="read out as “Close”">
    <Icon name="x" label="Close" />
  </Case>
);
