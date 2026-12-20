import { useState } from "react";
import { themeStore } from "./theme.ts";
import { ThemeSwitch } from "./ThemeSwitch.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "ThemeSwitch", component: ThemeSwitch } satisfies StoryMeta;

/** A store that keeps its choice to itself, so the story never changes this device's theme. */
function ownStore() {
  const items = new Map<string, string>();
  return themeStore({
    storage: {
      read: (key) => items.get(key) ?? null,
      write: (key, value) => {
        if (value === null) items.delete(key);
        else items.set(key, value);
      },
    },
    root: { dataset: {} },
    matchMedia: () => ({ matches: false, addEventListener: () => {} }),
    events: { addEventListener: () => {} },
  });
}

export const Choice = () => {
  const [store] = useState(ownStore);
  return (
    <Case label="this story's own">
      <ThemeSwitch store={store} />
    </Case>
  );
};
