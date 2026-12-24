import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { programRow, programsBody } from "../subjects/programs.fixture.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { SettingsLink } from "./IconLink.tsx";

export default { title: "Way to Settings", component: SettingsLink } satisfies StoryMeta;

/** The link over a daemon with one program that waits. */
function Marked() {
  const [{ Provide }] = useState(() =>
    fakeSubjects(undefined, () => ({ body: programsBody([programRow()]) })),
  );
  return (
    <Provide>
      <ShownOnce selector=".bz-shell-icon-dot">
        <SettingsLink />
      </ShownOnce>
    </Provide>
  );
}

/** A program waits to be confirmed. */
export const ProgramWaits = () => <Marked />;
