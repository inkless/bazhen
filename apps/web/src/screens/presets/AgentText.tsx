import type { AgentToldResponse, PresetDefinition, ToldPart } from "@bazhen/protocol/web";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { useState } from "react";
import { useHost } from "../../host/hooks.ts";
import { useCameFrom } from "../../shell/router.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { WayBack } from "../../shell/WayBack.tsx";
import { useAgent } from "../../subjects/agent.ts";
import { AgentLabel, agentLabel } from "../../subjects/agent-name.tsx";
import { NO_PRESET, presetOf, usePresets } from "../../subjects/presets.ts";
import { useAgentTold, useStartTexts } from "../../subjects/start-texts.ts";
import { presetName } from "../agent/agent.ts";
import { failureOf } from "../../subjects/refusal.ts";
import { headOf, Says, StartsLayout, TodaysText } from "./PresetsScreen.tsx";
import { Fold, Told } from "./Told.tsx";

const pieces = (text: string) => [{ kind: "words", text }] as const;

const Worktree = ({ text, isOpen = false }: { text: string; isOpen?: boolean }) => (
  <Fold
    title="Its worktree"
    says="Where it works, and on which branch"
    pieces={pieces(text)}
    isOpen={isOpen}
  />
);

interface PartProps {
  readonly part: ToldPart;
  /** Whether it is all there is, so that it is open whichever part it is. */
  readonly isAll: boolean;
  readonly name: string;
  readonly preset: PresetDefinition | undefined;
}

function Part({ part: { of, text }, isAll, name, preset }: PartProps) {
  if (of === "worktree") return <Worktree text={text} />;
  if (of === "whole") {
    return (
      <div className="starts-part">
        <Told pieces={pieces(text)} />
      </div>
    );
  }
  if (of === "minimal") {
    const { title, says } = NO_PRESET.minimal;
    return <Fold title={title} says={says} pieces={pieces(text)} isOpen />;
  }
  const [title, says] =
    of === "preset" && preset === undefined ? [name, "Its preset's words"] : headOf(of, preset);
  return <Fold title={title} says={says} pieces={pieces(text)} isOpen={isAll || of !== "shared"} />;
}

const GOES_ON = "This agent goes on with the one below, also after a restart.";

/** What there is to know of today's text, beside the one it got. */
const NOTES: Readonly<Record<string, readonly [string, string]>> = {
  different: ["Today's text is different.", GOES_ON],
  gone: ["Its preset is no longer there.", GOES_ON],
  noFolder: [
    "Its project's folder is no longer there,",
    "so Bazhen can't tell whether today's text is different.",
  ],
};

interface GotProps {
  readonly told: AgentToldResponse;
  readonly name: string;
  readonly preset: PresetDefinition | undefined;
}

/** The text the agent got. */
function Got({ told, name, preset }: GotProps) {
  if (told.kind === "unkept") {
    return (
      <p>
        The text this agent got wasn't kept: it was started before Bazhen kept them. If it is
        restarted, it gets today's.
      </p>
    );
  }
  if (told.kind === "nothing") {
    return told.worktree === undefined ? (
      <p>Bazhen told it nothing.</p>
    ) : (
      <>
        <Says>Bazhen told it nothing but this.</Says>
        <div className="starts-told">
          <Worktree text={told.worktree} isOpen />
        </div>
      </>
    );
  }
  const note = NOTES[told.today];
  return (
    <>
      {note !== undefined && (
        <p className="starts-note">
          <b>{note[0]}</b> {note[1]}
        </p>
      )}
      <div className="starts-told">
        {told.parts.map((part, i) => (
          <Part key={i} part={part} isAll={told.parts.length === 1} name={name} preset={preset} />
        ))}
      </div>
    </>
  );
}

interface AgentTextProps {
  readonly id: string;
  readonly size: SizeClass;
}

/** The text one agent was given at its launch, and today's a press away, among what agents start with. */
export function AgentText({ id, size }: AgentTextProps) {
  const [shown, setShown] = useState<"got" | "today">("got");
  const agent = useAgent(id);
  const from = useCameFrom();
  // With the file that was open there.
  const back = from?.name === "agent" && from.id === id ? from : ({ name: "agent", id } as const);
  const card = (agent.status !== "loading" && agent.data?.card) || null;
  const { onShown } = useHost();
  const { read, readAgain } = useAgentTold(id, onShown, card?.generation ?? null);
  const texts = useStartTexts(onShown);
  const book = usePresets(true);
  const presets = book.read.status === "ready" ? book.read.presets : [];
  const key = card === null ? null : presetOf(card);
  const preset = presets.find((one) => one.key === key);
  const label = card === null ? "Agent" : agentLabel(card, false);
  const told = read.status === "ready" ? read.answer : undefined;
  const name = card === null ? "What it started with" : (preset?.title ?? presetName(key, told));
  const hasToday = card !== null && told !== undefined && told.kind !== "nothing";
  const got = told && <Got told={told} name={name} preset={preset} />;
  return (
    <StartsLayout
      at={key === null ? undefined : { of: "preset", key }}
      presets={presets}
      texts={texts.read}
      title={name}
      size={size}
      back={
        <WayBack to={back}>
          <AgentLabel label={label} />
        </WayBack>
      }
    >
      {read.status === "reading" && <p role="status">Reading what it was told…</p>}
      {read.status === "failed" && (
        <ErrorState
          message={`Couldn't read what it was told: ${failureOf(read.error)}`}
          onRetry={readAgain}
        />
      )}
      {hasToday ? (
        <div className="starts-either">
          <SegmentedControl
            mode="tabs"
            label="Which text"
            items={[
              { id: "got", label: `As ${label} got it` },
              { id: "today", label: "As it is today" },
            ]}
            selected={shown}
            onSelect={setShown}
          >
            {shown === "got" ? (
              got
            ) : (
              <Today
                texts={texts}
                of={key}
                isMinimal={told.kind === "told" && told.minimal}
                isGone={told.kind === "told" && told.today === "gone"}
                presets={presets}
              />
            )}
          </SegmentedControl>
        </div>
      ) : (
        got
      )}
    </StartsLayout>
  );
}

interface TodayProps {
  readonly texts: ReturnType<typeof useStartTexts>;
  readonly of: string | null;
  readonly isMinimal: boolean;
  readonly isGone: boolean;
  readonly presets: readonly PresetDefinition[];
}

function Today({ texts, of: key, isMinimal, isGone, presets }: TodayProps) {
  if (isGone) return <p>Its preset is no longer there, so it has no text today.</p>;
  const ofNone = { of: isMinimal ? "minimal" : "text" } as const;
  const own = key === null && texts.read.status === "ready" && texts.read.answer.own !== "";
  return (
    <>
      <TodaysText
        texts={texts}
        show={key === null ? ofNone : { of: "preset", key }}
        presets={presets}
        missing="Its preset has another name now. Pick it in the list to see its text."
      />
      {own && (
        <section className="starts-opening">
          <h3>All agents</h3>
          <TodaysText texts={texts} show={{ of: "own" }} presets={presets} />
        </section>
      )}
    </>
  );
}
