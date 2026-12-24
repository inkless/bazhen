import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { DeviceContext } from "../../shell/device-settings.ts";
import { fakeDevice } from "../../shell/device-settings.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { SettingsScreen } from "./SettingsScreen.tsx";

export default { title: "Settings", component: SettingsScreen } satisfies StoryMeta;

/** The screen over a device of the story's own, so it never changes this one's settings. */
function Over({ stored }: { stored?: Record<string, string> }) {
  const [{ store }] = useState(() => fakeDevice(stored));
  return (
    <FakeApp>
      <DeviceContext value={store}>
        <SettingsScreen />
      </DeviceContext>
    </FakeApp>
  );
}

export const Defaults = () => <Over />;

/** A text size chosen, at the end of its range. */
export const LargestText = () => <Over stored={{ "bazhen.fontSize": "20" }} />;

/** Values stored by hand that can't be used. */
export const Unusable = () => (
  <Over
    stored={{
      "bazhen.terminalTheme": "auto",
      "bazhen.fontFamily": "Iosevka,,Menlo",
      "bazhen.fontSize": "huge",
      "bazhen.keyMap": '{\n  "ctrl+j": "one"\n  "ctrl+k": "two"\n}',
    }}
  />
);
