import { useState } from "react";
import { ColoursSwitch } from "./ColoursSwitch.tsx";
import { Case, ownThemeStore, type StoryMeta } from "./story-kit.tsx";

export default { title: "ColoursSwitch", component: ColoursSwitch } satisfies StoryMeta;

export const Choice = () => {
  const [store] = useState(ownThemeStore);
  return (
    <Case label="this story's own">
      <ColoursSwitch store={store} />
    </Case>
  );
};
