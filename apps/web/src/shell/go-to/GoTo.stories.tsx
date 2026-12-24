import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { AppKeysProvider } from "../keys/AppKeys.tsx";
import { appKeyHandlers } from "../keys/listen.ts";
import type { AppAction } from "../keys/table.ts";
import { goToSources } from "./go-to.fixture.ts";
import { GoTo } from "./GoTo.tsx";

export default { title: "GoTo", component: GoTo, overlay: true } satisfies StoryMeta;

const SOURCES = goToSources();

const ACTIONS: readonly AppAction[] = [
  "needs-you",
  "tasks",
  "fleet.focus",
  "fleet.toggle",
  "details.toggle",
  "shortcuts",
];

/** Each of the shell's actions doable, as a large window's shell makes them, before Go to draws. */
function largeWindowKeys() {
  const handlers = appKeyHandlers(() => undefined);
  for (const action of ACTIONS) handlers.register(action, () => undefined);
  return handlers;
}

/** Open as the story draws, so its screenshot is Go to; Escape or the close still close it. */
function Open() {
  const [isOpen, setOpen] = useState(true);
  const [handlers] = useState(largeWindowKeys);
  return (
    <AppKeysProvider handlers={handlers}>
      <GoTo
        isOpen={isOpen}
        onOpenChange={setOpen}
        close={() => setOpen(false)}
        agents={SOURCES.agents}
        shells={SOURCES.shells}
        projects={SOURCES.projects}
        onProject={() => undefined}
        onShell={() => undefined}
        apple={false}
      />
    </AppKeysProvider>
  );
}

/** Nothing typed: the first actions with their keys, then every agent with its project. */
export const Opened = () => <Open />;
