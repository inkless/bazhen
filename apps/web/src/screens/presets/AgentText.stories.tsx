import type { AgentToldResponse } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { useSizeClass } from "../../shell/size.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { START_TEXTS } from "../../subjects/start-texts.fixture.ts";
import { agentBody, wireCard, wireId } from "../agent/agent.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { AgentText } from "./AgentText.tsx";
import { TOLD } from "./agent-text.fixture.ts";

export default { title: "The text an agent got", component: AgentText } satisfies StoryMeta;

const ID = wireId("agent", 1);
const PRESETS = [
  LEAD,
  presetDefinition("release-writer", { title: "Release writer", source: "user" }),
];

interface OverProps {
  readonly told: AgentToldResponse;
  readonly preset?: string | null;
  readonly size?: SizeClass;
}

function Over({ told, preset = "release-writer", size }: OverProps) {
  const here = useSizeClass();
  const labels: Record<string, string> = preset === null ? {} : { role: preset };
  const body = agentBody({ card: wireCard({ name: "ada", labels }) });
  return (
    <FakeApp
      presets={PRESETS}
      serve={() => ({ body })}
      answer={(path) => {
        if (path === `/v1/agents/${ID}/told`) return told;
        return path === "/v1/presets/texts" ? START_TEXTS : presetsAnswer(PRESETS);
      }}
    >
      <AgentText id={ID} size={size ?? here} />
    </FakeApp>
  );
}

/** Today's text is another one. */
export const Changed = () => <Over told={TOLD.changed} />;

export const ChangedCompact = () => <Over told={TOLD.changed} size="compact" />;

/** Started with no preset. */
export const NoPreset = () => <Over told={TOLD.noPreset} preset={null} />;

export const Minimal = () => <Over told={TOLD.minimal} preset={null} />;

/** A Minimal agent from before there were words for one. */
export const ToldNothing = () => <Over told={TOLD.nothing} preset={null} />;

/** From before the parts of a text were kept. */
export const Whole = () => <Over told={TOLD.whole} />;

export const PresetGone = () => <Over told={TOLD.gone} preset="scribe" />;

export const FolderGone = () => <Over told={TOLD.noFolder} />;

export const OnlyItsWorktree = () => <Over told={TOLD.worktreeOnly} preset={null} />;

export const NotKept = () => <Over told={TOLD.unkept} />;
