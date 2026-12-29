import { Overlaid, Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { DesktopComputer } from "../../host/desktop-bridge.ts";
import { useState } from "react";
import { desktopComputer, desktopComputers, fakeBridge } from "../../host/app-computers.fixture.ts";
import { appComputers } from "../../host/app-computers.ts";
import { HostContext } from "../../host/hooks.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import type { Host } from "../../host/host.ts";
import { OtherComputers } from "./OtherComputers.tsx";

export default {
  title: "OtherComputers",
  component: OtherComputers,
  overlay: true,
} satisfies StoryMeta;

const LISTED: readonly DesktopComputer[] = [
  desktopComputer("mac", { name: "Mac", destination: "mac" }),
  desktopComputer("nas", {
    name: "The build machine in the basement, the one with the two screens",
    destination: "ssh://someone@build-machine-in-the-basement.internal.example.com:2222",
    isAway: true,
  }),
  desktopComputer("box", { name: "dev box", destination: "me@my-dev-box" }),
];

const REFUSED =
  "Nothing was changed, and the old address is kept. ssh: connect to host my-dev-box port 22: " +
  "Connection refused. Try again once that computer is on, or remove it and add it again.";

/** The section at the width Settings gives it, in a desktop app that adds and changes nothing. */
function Over({ others }: { others: readonly DesktopComputer[] }) {
  const [host] = useState<Host>(() => {
    const { bridge } = fakeBridge(desktopComputers(...others), () => ({
      kind: "refused",
      why: REFUSED,
    }));
    return { ...fakeHost("granted", "desktop").host, computers: appComputers(bridge) };
  });
  return (
    <HostContext value={host}>
      <Overlaid>
        <ShownOnce selector=".programs">
          <div className="settings-body">
            <OtherComputers />
          </div>
        </ShownOnce>
      </Overlaid>
    </HostContext>
  );
}

/** None added yet. */
export const InTheDesktopApp = () => <Over others={[]} />;

/** Three, one of them away, with a name and an address too long for their line. */
export const Listed = () => <Over others={LISTED} />;

/** The arrows, and for a mouse the handle, on all but this computer. */
export const Reordering = () => (
  <Pressed names={["Reorder"]}>
    <Over others={LISTED} />
  </Pressed>
);

/** The window to add one. */
export const Adding = () => (
  <Pressed names={["Add a computer"]}>
    <Over others={LISTED} />
  </Pressed>
);

/** A change that ssh didn't get through with. */
export const EditRefused = () => (
  <Pressed names={["Edit dev box", "Save"]} until="[role=alert]">
    <Over others={LISTED} />
  </Pressed>
);

/** What a removal asks first. */
export const Removing = () => (
  <Pressed names={["Edit dev box", "Remove computer…"]}>
    <Over others={LISTED} />
  </Pressed>
);
