import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { Kbd } from "./Kbd.tsx";

export default { title: "Kbd", component: Kbd } satisfies StoryMeta;

const CHORDS = ["mod+k", "mod+shift+p", "ctrl+shift+enter", "escape", "alt+arrowup", "f2"];

export const Apple = () =>
  CHORDS.map((chord) => (
    <Case key={chord} label={chord}>
      <Kbd chord={chord} apple />
    </Case>
  ));

export const LinuxAndWindows = () =>
  CHORDS.map((chord) => (
    <Case key={chord} label={chord}>
      <Kbd chord={chord} apple={false} />
    </Case>
  ));

export const InText = () => (
  <p>
    Press <Kbd chord="mod+k" apple={false} /> to go to an agent, or{" "}
    <Kbd chord="escape" apple={false} /> to close.
  </p>
);
