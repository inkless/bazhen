import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { pluginRow, pluginsBody } from "../subjects/plugins.fixture.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { SettingsLink } from "./IconLink.tsx";

export default { title: "Way to Settings", component: SettingsLink } satisfies StoryMeta;

/** The link over a daemon with one plugin that waits. */
function Marked() {
  const [{ Provide }] = useState(() =>
    fakeSubjects(undefined, () => ({ body: pluginsBody([pluginRow()]) })),
  );
  return (
    <Provide>
      <ShownOnce selector=".bz-shell-icon-dot">
        <SettingsLink />
      </ShownOnce>
    </Provide>
  );
}

/** A plugin waits to be confirmed. */
export const PluginWaits = () => <Marked />;
