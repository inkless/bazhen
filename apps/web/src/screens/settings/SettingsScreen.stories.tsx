import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { ShownOnce } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { DeviceContext } from "../../shell/device-settings.ts";
import { fakeDevice } from "../../shell/device-settings.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { devicesAnswer, pairedDevice } from "../../subjects/devices.fixture.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { type Serve, wireId } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { computerRow, computersBody, heldRow } from "../../subjects/computers.fixture.ts";
import { programRow, programsBody } from "../../subjects/programs.fixture.ts";
import { SettingsScreen } from "./SettingsScreen.tsx";

export default { title: "Settings", component: SettingsScreen } satisfies StoryMeta;

const THIS = pairedDevice(1);
const DEVICES = devicesAnswer([THIS, pairedDevice(9, { name: "iPad" })], THIS.id);

const PRESETS = presetsAnswer([LEAD, presetDefinition("writer", { source: "user" })]);

const shells = (count: number) => Array.from({ length: count }, (_, n) => wireId("term", n + 1));

interface OverProps {
  readonly stored?: Record<string, string>;
  readonly kept?: number;
  readonly serve?: Serve;
}

/**
 * The screen over a device of the story's own, so it never changes this one's settings; `kept`
 * shells don't answer a change of the theme.
 */
function Over({ stored, kept = 0, serve = () => undefined }: OverProps) {
  const [{ store }] = useState(() => fakeDevice(stored));
  return (
    <FakeApp
      answer={(path) => {
        if (path === "/v1/devices") return DEVICES;
        return path === "/v1/presets" ? PRESETS : { kept: shells(kept) };
      }}
      serve={serve}
    >
      <DeviceContext value={store}>
        <ProjectsProvider>
          <SettingsScreen size="large" />
        </ProjectsProvider>
      </DeviceContext>
    </FakeApp>
  );
}

export const Defaults = () => <Over />;

/** A text size chosen, at the end of its range. */
export const LargestText = () => <Over stored={{ "bazhen.fontSize": "20" }} />;

/** Light chosen while two of the running shells don't answer. */
export const ShellsKept = () => (
  <Chosen label="Theme" choice="Light">
    <Over kept={2} />
  </Chosen>
);

/** Its children once `choice` is picked under `label` and what came of it shows. */
function Chosen(props: {
  readonly label: string;
  readonly choice: string;
  readonly children: ReactNode;
}) {
  const { label, choice, children } = props;
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const radios = box.current?.querySelectorAll(`[aria-label="${label}"] label`) ?? [];
    const radio = [...radios].find((each) => each.textContent === choice);
    radio?.querySelector("input")?.click();
  }, [label, choice]);
  return (
    <div ref={box}>
      <ShownOnce selector="[role=status] .settings-problem">{children}</ShownOnce>
    </div>
  );
}

/** Values stored by hand that can't be used. */
export const Unusable = () => (
  <Over
    stored={{
      "bazhen.fontFamily": "Iosevka,,Menlo",
      "bazhen.fontSize": "huge",
      "bazhen.keyMap": '{\n  "ctrl+j": "one"\n  "ctrl+k": "two"\n}',
    }}
  />
);

/** An old keys.toml still there, which is said under Terminal keys. */
export const KeysFileLeft = () => (
  <Over
    serve={({ view }) =>
      view === "keys"
        ? { body: { fields: { problemCount: 0, keysFileLeft: true }, lists: {} } }
        : undefined
    }
  />
);

/** Programs and other computers, one of each still to be let in, as they stand under each other. */
export const Outside = () => (
  <Over
    serve={({ view }) => {
      if (view === "programs") return { body: programsBody([programRow()]) };
      if (view !== "computers") return undefined;
      const mac = heldRow("unreachable", { waiting: 2 });
      return { body: computersBody([computerRow({ name: "devbox", ssh: "devbox" }), mac]) };
    }}
  />
);
