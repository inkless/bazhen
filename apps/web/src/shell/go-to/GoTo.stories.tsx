import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { AppKeysProvider, useAppKey } from "../keys/AppKeys.tsx";
import { goToSources } from "./go-to.fixture.ts";
import { GoTo } from "./GoTo.tsx";

export default { title: "GoTo", component: GoTo } satisfies StoryMeta;

const SOURCES = goToSources();

const none = () => undefined;

/** Makes each of the shell's actions doable, as a large window's shell does. */
function Actions() {
  useAppKey("needs-you", none);
  useAppKey("fleet.focus", none);
  useAppKey("fleet.toggle", none);
  useAppKey("details.toggle", none);
  useAppKey("shortcuts", none);
  return null;
}

/** Open as the story draws, so its screenshot is Go to; Escape or the close still close it. */
function Open() {
  const [isOpen, setOpen] = useState(true);
  return (
    <AppKeysProvider>
      <Actions />
      <GoTo
        isOpen={isOpen}
        onOpenChange={setOpen}
        close={() => setOpen(false)}
        agents={SOURCES.agents}
        shells={SOURCES.shells}
        apple={false}
      />
    </AppKeysProvider>
  );
}

/** Nothing typed: the first actions with their keys, then every agent with its project. */
export const Opened = () => <Open />;
