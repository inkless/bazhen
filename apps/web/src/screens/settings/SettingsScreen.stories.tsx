import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { ShownOnce } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { desktopComputer, desktopComputers, fakeBridge } from "../../host/app-computers.fixture.ts";
import type { DesktopBridge } from "../../host/desktop-bridge.ts";
import { DeviceContext } from "../../shell/device-settings.ts";
import { fakeDevice } from "../../shell/device-settings.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { devicesAnswer, pairedDevice } from "../../subjects/devices.fixture.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { listedSkill, RELEASE_NOTE, skillsAnswer } from "../../subjects/skills.fixture.ts";
import { WEEK } from "../../subjects/spending.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { computerRow, computersBody, heldRow } from "../../subjects/computers.fixture.ts";
import { configBody } from "../../subjects/config.fixture.ts";
import { confirmedPlugin, pluginRow, pluginsBody } from "../../subjects/plugins.fixture.ts";
import { serveSettings } from "./settings.fixture.ts";
import { SettingsScreen } from "./SettingsScreen.tsx";

export default { title: "Settings", component: SettingsScreen } satisfies StoryMeta;

const THIS = pairedDevice(1);
const DEVICES = devicesAnswer([THIS, pairedDevice(9, { name: "iPad" })], THIS.id);

const PRESETS = [LEAD, presetDefinition("writer", { source: "user" })];

const shells = (count: number) => Array.from({ length: count }, (_, n) => wireId("term", n + 1));

interface OverProps {
  readonly stored?: Record<string, string>;
  readonly kept?: number;
  /** What the views hold that aren't empty. */
  readonly bodies?: Parameters<typeof serveSettings>[0];
  readonly bridge?: DesktopBridge;
  /** The person's own files that change what agents are told. */
  readonly files?: string[];
  /** The person's skills, where there are any. */
  readonly skills?: Parameters<typeof skillsAnswer>[0];
}

/**
 * The screen over a device of the story's own, so it never changes this one's settings; `kept`
 * shells don't answer a change of the theme.
 */
function Over({ stored, kept = 0, bodies, files = [], skills, ...app }: OverProps) {
  const [{ store }] = useState(() => fakeDevice(stored));
  return (
    <FakeApp
      answer={(path) => {
        if (path === "/v1/devices") return DEVICES;
        if (path.startsWith("/v1/spending")) return WEEK;
        if (path === "/v1/skills") return skillsAnswer(skills);
        return path === "/v1/presets" ? presetsAnswer(PRESETS, { files }) : { kept: shells(kept) };
      }}
      serve={serveSettings(bodies)}
      {...app}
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

/** With words of the person's own for all agents. */
export const OwnWords = () => <Over files={["AGENTS.md"]} />;

/** With skills, one of them left out, and a tool that takes none. */
export const Skills = () => (
  <Over
    skills={{
      skills: [
        listedSkill("question-plan", "Question me about a plan before anything is built."),
        RELEASE_NOTE,
      ],
      problems: [
        {
          file: "skills/weekly-report/SKILL.md",
          problem: "line 3: its description must be text",
        },
      ],
      refused: [
        {
          harness: "claude-code",
          launcher: null,
          why: "your organization's settings let it load no plugin folder",
        },
      ],
    }}
  />
);

/** A text size chosen, at the end of its range. */
export const LargestText = () => <Over stored={{ "bazhen.fontSize": "20" }} />;

/** Light chosen while two of the running shells don't answer. */
export const ShellsKept = () => (
  <Chosen label="Theme" choice="Light">
    <Over kept={2} />
  </Chosen>
);

const LOOK_EVERY_MS = 50;

/** Its children once `choice` is picked under `label` and what came of it shows. */
function Chosen(props: {
  readonly label: string;
  readonly choice: string;
  readonly children: ReactNode;
}) {
  const { label, choice, children } = props;
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // The page draws its parts once they are read.
    const look = setInterval(() => {
      const radios = box.current?.querySelectorAll(`[aria-label="${label}"] label`) ?? [];
      const radio = [...radios].find((each) => each.textContent === choice);
      if (radio === undefined) return;
      clearInterval(look);
      radio.querySelector("input")?.click();
    }, LOOK_EVERY_MS);
    return () => clearInterval(look);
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
  <Over bodies={{ keys: { fields: { problemCount: 0, keysFileLeft: true }, lists: {} } }} />
);

/** A mistake in config.toml, said at the head of the page with a way to its part. */
export const ConfigMistake = () => (
  <Over bodies={{ config: configBody([{ line: 12, setting: "memory.remind_at" }]) }} />
);

/** A plugin still to be let in, and the computers with messages on, as they stand in a browser. */
export const Outside = () => (
  <Over
    bodies={{
      plugins: pluginsBody([pluginRow()]),
      computers: computersBody([
        computerRow({ id: wireId("host", 3), name: "devbox", ssh: "devbox" }),
        heldRow("unreachable", { waiting: 2 }),
      ]),
    }}
  />
);

/** Plugins, with the approver under them. */
export const PluginsAndApprover = () => (
  <Over
    bodies={{
      plugins: pluginsBody([
        confirmedPlugin({
          id: "github-links",
          title: "GitHub pull requests",
          folder: "/home/me/.config/bazhen/plugins/github-links",
        }),
        pluginRow(),
      ]),
    }}
  />
);

const { bridge: BRIDGE } = fakeBridge(
  desktopComputers(
    desktopComputer(wireId("host", 1), { name: "Mac", destination: "my-mac" }),
    desktopComputer("box", { name: "dev box", isAway: true }),
  ),
);

/** In the desktop app, whose list of computers has a switch for messages at each. */
export const InTheDesktopApp = () => (
  <Over bridge={BRIDGE} bodies={{ computers: computersBody([computerRow()]) }} />
);
