import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { PairBrowser } from "./PairBrowser.tsx";

export default {
  title: "Pair a browser",
  component: PairBrowser,
} satisfies StoryMeta;

/** As an unpaired browser opens the app. */
export const Empty = () => (
  <FakeApp>
    <PairBrowser />
  </FakeApp>
);

/** One whose pairing was removed. */
export const Removed = () => (
  <FakeApp unpaired="removed">
    <PairBrowser />
  </FakeApp>
);
