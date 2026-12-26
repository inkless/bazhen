import { Overlaid, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { OtherFolder } from "./OtherFolder.tsx";
import { usedBody } from "./shells.fixture.ts";

export default {
  title: "Other folder",
  component: OtherFolder,
  overlay: true,
} satisfies StoryMeta;

const USED = usedBody(["/home/dev/src/larkspur", "/home/dev/src/fernhill"]);

/** The dialog as it opens, with the folders used last. */
export const Opened = () => (
  <FakeApp serve={({ view }) => (view === "recent_folders" ? { body: USED } : undefined)}>
    <Overlaid>
      <OtherFolder isOpen onOpenChange={() => undefined} />
    </Overlaid>
  </FakeApp>
);
