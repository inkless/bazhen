import { Overlaid, Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ReactNode } from "react";
import { COMPUTER, EXPIRED, devicesAnswer, pairedDevice } from "../../subjects/devices.fixture.ts";
import type { Device } from "../../subjects/devices.ts";
import { refused } from "../../subjects/programs.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { Devices } from "./Devices.tsx";

export default { title: "Devices", component: Devices, overlay: true } satisfies StoryMeta;

const THIS = pairedDevice(2, { name: "Firefox on the laptop" });
const SEVERAL = [
  pairedDevice(1, { name: "Pixel" }),
  THIS,
  pairedDevice(9, { name: "iPad", origin: null }),
  pairedDevice(12, { name: "PC", ...COMPUTER }),
  pairedDevice(20, { name: "Old phone", ...EXPIRED }),
];

/** The section at the width Settings gives it, in the browser that is `THIS`. */
function Listed({
  devices,
  answer = () => devicesAnswer(devices, THIS.id),
  children = <Devices />,
}: {
  devices: readonly Device[];
  answer?: () => unknown;
  children?: ReactNode;
}) {
  return (
    <FakeApp answer={answer}>
      <ShownOnce selector=".devices">
        <div className="settings-body">{children}</div>
      </ShownOnce>
    </FakeApp>
  );
}

export const Several = () => <Listed devices={SEVERAL} />;

/** The question for another device. */
export const Removing = () => (
  <Listed devices={SEVERAL}>
    <Pressed names={["Remove, Pixel"]} until="[role=alertdialog]">
      <Overlaid>
        <Devices />
      </Overlaid>
    </Pressed>
  </Listed>
);

/** The question for the device the person is on. */
export const RemovingThisOne = () => (
  <Listed devices={SEVERAL}>
    <Pressed names={["Remove, Firefox on the laptop"]} until="[role=alertdialog]">
      <Overlaid>
        <Devices />
      </Overlaid>
    </Pressed>
  </Listed>
);

/** The desktop app's window, which isn't one of them. */
export const InTheDesktopApp = () => (
  <FakeApp where="desktop" answer={() => devicesAnswer(SEVERAL, pairedDevice(30).id)}>
    <ShownOnce selector=".devices">
      <div className="settings-body">
        <Devices />
      </div>
    </ShownOnce>
  </FakeApp>
);

/** A browser let in without pairing isn't shown them. */
export const Unpaired = () => (
  <Listed devices={[]} answer={() => Promise.reject(refused("forbidden", "not paired"))} />
);

export const Failed = () => (
  <Listed devices={[]} answer={() => Promise.reject(refused("internal", "the disk is full"))} />
);
