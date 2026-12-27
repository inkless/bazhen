import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { StartsPage } from "../../shell/routes.ts";
import type { SizeClass } from "../../shell/Shell.tsx";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { START_TEXTS } from "../../subjects/start-texts.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { PresetsScreen } from "./PresetsScreen.tsx";

export default { title: "What agents start with", component: PresetsScreen } satisfies StoryMeta;

const PRESETS = [
  LEAD,
  presetDefinition("release-writer", { title: "Release writer", source: "user" }),
];

interface OverProps {
  readonly show?: StartsPage;
  readonly size?: SizeClass;
}

const Over = ({ show, size = "large" }: OverProps) => (
  <FakeApp
    presets={PRESETS}
    answer={(path) => (path === "/v1/presets/texts" ? START_TEXTS : presetsAnswer(PRESETS))}
  >
    <PresetsScreen show={show} size={size} />
  </FakeApp>
);

/** A person's own preset, which names a folder. */
export const OwnPreset = () => <Over show={{ of: "preset", key: "release-writer" }} />;

export const SharedText = () => <Over show={{ of: "text" }} />;

export const Reminders = () => <Over show={{ of: "reminders" }} />;

/** The tools of the harness that offers fewer where an agent only reads. */
export const Tools = () => <Over show={{ of: "tools", harness: "codex" }} />;

/** The list by itself, as a compact window shows it. */
export const List = () => <Over size="compact" />;
