import { Icon } from "./Icon.tsx";
import { ICONS, type IconName } from "./icons.generated.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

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
