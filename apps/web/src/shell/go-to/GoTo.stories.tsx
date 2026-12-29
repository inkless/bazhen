import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { AppKeysProvider } from "../keys/AppKeys.tsx";
import { appKeyHandlers } from "../keys/listen.ts";
import type { AppAction } from "../keys/table.ts";
import { namedFile, namedFolder, namedTask } from "../../subjects/search.fixture.ts";
import { searchPath } from "../../subjects/search.ts";
import type { NamesSought } from "../../subjects/names.ts";
import { goToAgent, goToSources, goToTask } from "./go-to.fixture.ts";
import { GoTo } from "./GoTo.tsx";

export default { title: "GoTo", component: GoTo, overlay: true } satisfies StoryMeta;

const SOURCES = goToSources({
  agents: [
    goToAgent("agent_lark-lead", { headline: { text: "Reviewing the sync PR's second round" } }),
    goToAgent("agent_LK-214"),
    goToAgent("agent_fern-rev", { project: "fern" }),
  ],
  tasks: [
    goToTask(214, { title: "Sync conflicts resolve without a reload" }),
    goToTask(21, { title: "Trim the cache on startup" }),
    goToTask(198, { title: "The rail keeps its width" }),
  ],
});

/** What the notebook has by its name, of whatever is typed. */
const NAMES = [
  namedFolder("mailbox", "tasks/LK-301/pictures"),
  namedTask(171, "Find every page that names the mailbox"),
  namedFolder("mailbox-old", "plans"),
  namedFile("mailbox.html", [198, "The rail keeps its width"]),
  namedFile("mailbox-steps.md", [21, "Trim the cache on startup"], { alike: 3 }),
];

const ACTIONS: readonly AppAction[] = [
  "needs-you",
  "tasks",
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
  const [sought, ask] = useState<NamesSought | null>(null);
  return (
    <AppKeysProvider handlers={handlers}>
      <GoTo
        isOpen={isOpen}
        onOpenChange={setOpen}
        close={() => setOpen(false)}
        agents={SOURCES.agents}
        tasks={SOURCES.tasks}
        shells={SOURCES.shells}
        names={sought && { path: searchPath(sought), names: NAMES, hasFailed: false }}
        onNames={ask}
        onSeek={() => undefined}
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
