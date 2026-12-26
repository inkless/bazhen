import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { AppKeysProvider } from "./AppKeys.tsx";
import { ShortcutList, type ShortcutListProps } from "./ShortcutList.tsx";

export default {
  title: "AppShortcutList",
  component: ShortcutList,
  overlay: true,
} satisfies StoryMeta;

/** Open as the story draws, so its screenshot is the list; Escape or the close still close it. */
function Open(props: Omit<ShortcutListProps, "isOpen" | "onOpenChange">) {
  const [isOpen, setOpen] = useState(true);
  return <ShortcutList {...props} isOpen={isOpen} onOpenChange={setOpen} />;
}

/** Linux's keys, with the browsers' caveats on the keys they may take. */
export const Linux = () => <Open side="end" apple={false} />;

/** A Mac's keys, with their caveats. */
export const Mac = () => <Open side="end" apple />;

/** Linux's keys in the desktop window, which has those a browser keeps. */
export const Desktop = () => <Open side="end" apple={false} desktop />;

/** config.toml's keys over the defaults: a key moved, one unbound, one the browser keeps, a terminal's, and what wasn't applied. */
export const FromConfig = () => (
  <AppKeysProvider
    served={{
      app: [
        { id: "goto", chords: ["mod+j"] },
        { id: "fleet.toggle", chords: [] },
        { id: "needs-you", chords: ["mod+t"] },
        { id: "zoom", chords: ["mod+z"] },
      ],
      terminal: [
        { id: "ctrl+enter", text: "\n" },
        { id: "ctrl+shift+arrowup", text: "\u001b[1;6A" },
        { id: "ctrl+shift+n", text: "new" },
      ],
      problems: [
        {
          id: "0",
          key: "keys.app.Goto",
          problem: "an action's name is lowercase words joined by dots, as agent.next",
        },
      ],
      problemCount: 1,
      keysFileLeft: false,
    }}
  >
    <Open side="end" apple={false} />
  </AppKeysProvider>
);
