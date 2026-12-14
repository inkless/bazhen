import { useState } from "react";
import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { deviceStorageOf } from "../storage.ts";
import { themeStore } from "./theme.ts";
import { ThemeSwitch } from "./ThemeSwitch.tsx";

export default { title: "ThemeSwitch", component: ThemeSwitch } satisfies StoryMeta;

/** A store that keeps its choice to itself, so the story never changes this device's theme. */
function ownStore() {
  const items = new Map<string, string>();
  return themeStore({
    storage: deviceStorageOf(() => ({
      getItem: (key) => items.get(key) ?? null,
      setItem: (key, value) => void items.set(key, value),
      removeItem: (key) => void items.delete(key),
    })),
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
