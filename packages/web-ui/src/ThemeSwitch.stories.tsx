import { useState } from "react";
import { ThemeSwitch } from "./ThemeSwitch.tsx";
import { Case, ownThemeStore, type StoryMeta } from "./story-kit.tsx";

export default { title: "ThemeSwitch", component: ThemeSwitch } satisfies StoryMeta;

export const Choice = () => {
  const [store] = useState(ownThemeStore);
  return (
    <Case label="this story's own">
      <ThemeSwitch store={store} />
    </Case>
  );
};
