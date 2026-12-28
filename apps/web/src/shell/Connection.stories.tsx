import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ReactNode } from "react";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { ConnectionBanner } from "./Connection.tsx";

export default { title: "Banner", component: ConnectionBanner } satisfies StoryMeta;

const nothing = () => undefined;
const DUE = { isDue: true, reload: nothing, close: nothing };

/** A centre's head, with a line of its screen under the banner. */
const Head = ({ children }: { children: ReactNode }) => (
  <div>
    {children}
    <p style={{ margin: "var(--space-12)" }}>The screen under it.</p>
  </div>
);

const Up = fakeSubjects().Provide;
const cut = fakeSubjects();
cut.down();
const Cut = cut.Provide;

/** The page can't reach Bazhen. */
export const CantReach = () => (
  <Cut>
    <Head>
      <ConnectionBanner renewal={DUE} />
    </Head>
  </Cut>
);

/** Bazhen is back and serves a newer page: as high as the one before it. */
export const Updated = () => (
  <Up>
    <Head>
      <ConnectionBanner renewal={DUE} />
    </Head>
  </Up>
);
