import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { START_TEXTS } from "../../subjects/start-texts.fixture.ts";
import { RELEASE_NOTE, RELEASE_NOTE_WHOLE, skillsAnswer } from "../../subjects/skills.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { PresetsScreen, type TodaysPage } from "./PresetsScreen.tsx";

export default { title: "What agents start with", component: PresetsScreen } satisfies StoryMeta;

const PRESETS = [
  LEAD,
  presetDefinition("release-writer", { title: "Release writer", source: "user" }),
];

const OWN = "- Write to me in Spanish. Commits stay in English.\n- Never push on a Friday.";

interface OverProps {
  readonly show?: TodaysPage;
  readonly size?: SizeClass;
  /** The files of the person's own beside the presets. */
  readonly files?: string[];
}

const Over = ({ show, size = "large", files = [] }: OverProps) => (
  <FakeApp
    presets={PRESETS}
    answer={(path) => {
      if (path === "/v1/skills") return skillsAnswer({ skills: [RELEASE_NOTE] });
      if (path === "/v1/skills/release-note") return RELEASE_NOTE_WHOLE;
      if (path !== "/v1/presets/texts") return presetsAnswer(PRESETS, { files });
      return { ...START_TEXTS, own: files.includes("AGENTS.md") ? OWN : "" };
    }}
  >
    <PresetsScreen show={show} size={size} />
  </FakeApp>
);

/** A person's own preset, which names a folder. */
export const OwnPreset = () => <Over show={{ of: "preset", key: "release-writer" }} />;

export const SharedText = () => <Over show={{ of: "text" }} />;

export const Minimal = () => <Over show={{ of: "minimal" }} />;

/** The person's own words for all agents. */
export const OwnWords = () => <Over show={{ of: "own" }} files={["AGENTS.md"]} />;

/** The same before they wrote any. */
export const NoOwnWords = () => <Over show={{ of: "own" }} />;

/** One of them in a file of the person's. */
export const Reminders = () => (
  <Over show={{ of: "reminders" }} files={["reminders/shortened.md"]} />
);

/** The tools of the harness that offers fewer where an agent only reads. */
export const Tools = () => <Over show={{ of: "tools", harness: "codex" }} />;

/** A skill of the person's, less what heads its file. */
export const Skill = () => <Over show={{ of: "skill", name: "release-note" }} />;

/** The same in a compact window, without the list. */
export const SkillCompact = () => (
  <Over show={{ of: "skill", name: "release-note" }} size="compact" />
);

/** The list by itself, as a compact window shows it. */
export const List = () => <Over size="compact" />;
