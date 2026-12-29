import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ThisBazhen as This } from "../../subjects/updates.ts";
import { thisBazhen, updatesBody } from "../../subjects/updates.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { ThisBazhen } from "./ThisBazhen.tsx";

export default { title: "This Bazhen", component: ThisBazhen } satisfies StoryMeta;

/** The part at the width Settings gives it. */
const Part = ({ here }: { here: This }) => (
  <ShownOnce selector="h2">
    <FakeApp serve={() => ({ body: updatesBody(null, "on", here) })}>
      <div className="settings-body">
        <ThisBazhen />
      </div>
    </FakeApp>
  </ShownOnce>
);

/** The desktop app set it up. */
export const App = () => <Part here={thisBazhen()} />;

/** It runs in a checkout, whose folder is long. */
export const Checkout = () => (
  <Part
    here={{
      version: "0.1.0-dev+52b92b426",
      folder:
        "/home/ada/workspace/a-folder-with-a-long-name/another-one-in-it/bazhen/target/release",
      checkout: true,
    }}
  />
);
