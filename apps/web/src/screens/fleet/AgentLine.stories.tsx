import { AgentColor, AgentIcon } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type PresetBook, definitionOf } from "../../subjects/presets.ts";
import { LEAD, presetDefinition } from "../../subjects/presets.fixture.ts";
import { AgentLine } from "./AgentLine.tsx";
import { NOW, ago, fleetLine } from "./fleet.fixture.ts";
import { type FleetLine, changedAt, since } from "./line.ts";
import "./fleet.css";

export default { title: "Agent line", component: AgentLine } satisfies StoryMeta;

/** The presets the lines are drawn with: the lead's icon is the one that ships. */
const PRESETS = new Map(
  [LEAD, presetDefinition("worker"), presetDefinition("reviewer")].map((preset) => [
    preset.key,
    preset,
  ]),
);

/** Lines as the rail lists them, at the rail's width, on its surface. */
function Rail({
  lines,
  current,
  presets = PRESETS,
}: {
  lines: FleetLine[];
  current?: string;
  presets?: PresetBook;
}) {
  return (
    <ul
      style={{
        width: 340,
        margin: 0,
        padding: "var(--space-6) var(--space-8)",
        background: "var(--color-surface-rail)",
        listStyle: "none",
      }}
    >
      {lines.map((line) => (
        <li key={line.id}>
          <AgentLine
            line={line}
            preset={definitionOf(line, presets)}
            delta={since(changedAt(line), NOW)}
            current={line.id === current}
          />
        </li>
      ))}
    </ul>
  );
}

/** Each lamp a running agent can show, from what its harness reports or what waits on you. */
export const Running = () => (
  <Rail
    lines={[
      fleetLine("LK-203"),
      fleetLine("LK-206", {
        needsYou: true,
        activity: "needs_approval",
        headline: { text: "Wants to run the migration against staging.", at: ago(40) },
      }),
      fleetLine("LK-207", {
        activity: "done",
        headline: { text: "Opened the pull request; CI is green.", at: ago(1800) },
        stateChangedAt: ago(1800),
      }),
      fleetLine("LK-208", { activity: "idle", headline: null, stateChangedAt: ago(7200) }),
      fleetLine("LK-209", {
        activity: "failed",
        headline: { text: "The e2e suite fails on the rail's width.", at: ago(300) },
      }),
      fleetLine("LK-210", { activity: "limited", stateChangedAt: ago(5) }),
    ]}
  />
);

/** Those on another computer: at work, waiting for the person, and out of reach. */
export const Remote = () => (
  <Rail
    lines={[
      fleetLine("LK-203"),
      fleetLine("LK-211", { remote: true, harness: "opencode" }),
      fleetLine("LK-212", { remote: true, harness: "opencode", needsYou: true }),
      fleetLine("LK-213", { remote: true, harness: "opencode", activity: "unknown" }),
    ]}
  />
);

/** The states of an agent's life around running, the last two ended and drawn dimmed. */
export const Lifecycle = () => (
  <Rail
    lines={(["starting", "closing", "lost", "exited", "unknown", "closed", "failed"] as const).map(
      (state, i) =>
        fleetLine(`FN-${i + 1}`, {
          state,
          headline: null,
          stateChangedAt: ago(30 * (i + 1)),
          contextUsedPercent: state === "starting" ? null : 12,
        }),
    )}
  />
);

/** Context at each of the meter's tones, full, and not reported. */
export const Context = () => (
  <Rail
    lines={[41, 85, 97, 100, null].map((contextUsedPercent, i) =>
      fleetLine(`LK-${i + 1}`, { contextUsedPercent, headline: null }),
    )}
  />
);

const MODELS = [
  fleetLine("LK-214"),
  fleetLine("LK-207", { model: "gpt-5.3-codex-spark", contextUsedPercent: 50 }),
  fleetLine("LK-209", { model: null, contextUsedPercent: 90 }),
  fleetLine("LK-211", { model: "claude-opus-5-6", contextUsedPercent: null }),
  fleetLine("LK-212", { labels: { preset: "reviewer" }, needsYou: true }),
  fleetLine("LK-213", { model: "bedrock/anthropic.claude-opus-5-6-v1:0-l" }),
];

/** The model each runs on: short, long, not known, with no percent, and as long as one gets. */
export const Models = () => <Rail lines={MODELS} />;

/** A lead marked, a reviewer, a one-off with no preset, one with no name, and long text cut. */
export const Presets = () => (
  <Rail
    lines={[
      fleetLine("lark-lead", {
        labels: { preset: "lead" },
        headline: {
          text: "Watching five tasks. One pull request is green and approved.",
          at: ago(12),
        },
      }),
      fleetLine("lark-rev", { labels: { preset: "reviewer" } }),
      fleetLine("scratch", { labels: {} }),
      fleetLine("nameless", { name: "", label: "lark (3f9a2c)" }),
      fleetLine("an-agent-whose-name-was-typed-by-somebody-with-a-lot-to-say", {
        headline: {
          text: "Tried the three-way merge first; it loses a deletion when both sides moved the same block, so the step now replays the log in order and asks only on a true clash.",
          at: ago(90),
        },
      }),
    ]}
  />
);

/** The open agent: the selected fill and the start-edge bar, beside lines that aren't. */
export const Current = () => (
  <Rail
    current="LK-206"
    lines={[
      fleetLine("LK-203"),
      fleetLine("LK-206", { contextUsedPercent: 85 }),
      fleetLine("LK-207", { activity: "done", contextUsedPercent: 97 }),
    ]}
  />
);

const ICONS = AgentIcon.options.map((icon, i) =>
  presetDefinition(icon, { icon, color: [...AgentColor.options, null][i % 4] ?? null }),
);

/** Every icon a preset's file can name, in each color and in none. */
export const PresetIcons = () => (
  <Rail
    presets={new Map(ICONS.map((preset) => [preset.key, preset]))}
    lines={ICONS.map(({ key }) =>
      fleetLine(`lark-${key}`, { labels: { preset: key }, headline: null }),
    )}
  />
);
