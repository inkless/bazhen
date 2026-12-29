import { Overlaid, Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import type { Update } from "../subjects/updates.ts";
import { update } from "../subjects/updates.fixture.ts";
import { WhatsNew } from "./NewVersion.tsx";
import { ToastsProvider } from "./toasts.tsx";

export default { title: "What's new", component: WhatsNew, overlay: true } satisfies StoryMeta;

/** What's new in `newer`, opened. */
function Opened({ newer }: { newer: Update }) {
  const [{ host }] = useState(fakeHost);
  return (
    <Pressed names={["What's new"]}>
      <Overlaid>
        <HostContext value={host}>
          <ToastsProvider>
            <WhatsNew update={newer} />
          </ToastsProvider>
        </HostContext>
      </Overlaid>
    </Pressed>
  );
}

/** With the command that updates, and what to do after it. */
export const WithCommand = () => <Opened newer={update()} />;

/** Where no command updates, and the release said nothing of what is new. */
export const LeastSaid = () => <Opened newer={update({ command: null, news: [] })} />;

/** As much as a release may say. */
export const MostSaid = () => (
  <Opened
    newer={update({
      version: "0.10.12-beta.10",
      command: "npm install -g bazhen@latest",
      news: Array.from({ length: 5 }, (_, n) =>
        `${n + 1}: ${"as long as a line may be ".repeat(8)}`.slice(0, 200),
      ),
    })}
  />
);
