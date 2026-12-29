import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { Looking, Update } from "../../subjects/updates.ts";
import { update, updatesBody } from "../../subjects/updates.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { Updates } from "./Updates.tsx";

export default { title: "Updates", component: Updates } satisfies StoryMeta;

/** The part at the width Settings gives it. */
const Part = ({ newer = null, looking }: { newer?: Update | null; looking?: Looking }) => (
  <ShownOnce selector="[role=switch]">
    <FakeApp serve={() => ({ body: updatesBody(newer, looking) })}>
      <div className="settings-body">
        <Updates />
      </div>
    </FakeApp>
  </ShownOnce>
);

/** It looks, and there is nothing newer. */
export const On = () => <Part />;

/** Turned off. */
export const Off = () => <Part looking="off" />;

/** A newer one, whose line at the page's head the person closed. */
export const Newer = () => <Part newer={update({ closed: true })} />;
