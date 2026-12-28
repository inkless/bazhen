import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { AgentWell, type AgentWellProps } from "./AgentWell.tsx";
import { agentSummary } from "./agent.fixture.ts";

export default { title: "Agent well", component: AgentWell } satisfies StoryMeta;

/** Wells one under another, each at a height that shows its head and its words. */
function Wells({
  wells,
  opened = true,
}: {
  wells: Omit<AgentWellProps, "terminal">[];
  /** Whether each has a terminal to open. */
  opened?: boolean;
}) {
  const [streams] = useState(() => fakeStreams({ screen: "> Reading the replay step.\r\n" }));
  return (
    <StreamsContext value={streams}>
      <div
        style={{
          display: "grid",
          gridTemplateColumns: "minmax(0, 1fr)",
          gap: "var(--space-12)",
          gridAutoRows: 200,
        }}
      >
        {wells.map((well) => (
          <div key={`${well.theme} ${well.agent.label}`} style={{ display: "flex" }}>
            <AgentWell
              {...well}
              terminal={opened ? { id: `term_${well.agent.label}`, generation: 1 } : null}
            />
          </div>
        ))}
      </div>
    </StreamsContext>
  );
}

const LAMPS = [
  agentSummary(),
  agentSummary({ label: "@lark-6", needsYou: true }),
  agentSummary({ label: "@lark-7", activity: "done" }),
  agentSummary({ label: "@lark-8", activity: "idle" }),
  agentSummary({ label: "@lark-9", activity: "failed" }),
];

/** Each lamp a running agent shows over its terminal, in the dark theme. */
export const Dark = () => <Wells wells={LAMPS.map((agent) => ({ agent, theme: "dark" }))} />;

/** The same lamps in the light theme. */
export const Light = () => <Wells wells={LAMPS.map((agent) => ({ agent, theme: "light" }))} />;

const REMOTE = agentSummary({
  label: "@lark-10",
  harness: "opencode",
  launcher: "devbox",
  project: null,
  cwd: "/workspace/app",
  remote: true,
});

/** Those on another computer, at work and out of reach, in both themes. */
export const Remote = () => (
  <Wells
    wells={[
      { agent: REMOTE, theme: "dark" },
      { agent: { ...REMOTE, label: "@lark-11", activity: "unknown" }, theme: "light" },
    ]}
  />
);

/** An agent with no name, called by its project. */
export const Nameless = () => (
  <Wells wells={[{ agent: agentSummary({ label: "lark (3f9a2c)" }), theme: "dark" }]} />
);

/** With no terminal to show, each saying why. */
export const WithoutTerminal = () => (
  <Wells
    opened={false}
    wells={[
      ...(["starting", "lost", "closed", "failed"] as const).map((state) =>
        agentSummary({ label: `@fern-${state}`, state }),
      ),
      agentSummary({
        label: "@fern-installing",
        state: "starting",
        harness: "codex",
        starting: { phase: "installing", doing: "installing Codex's server into its home" },
      }),
    ].map((agent) => ({ agent, theme: "dark" }))}
  />
);

/** A long directory cut before the name, and a name at its longest cut on a phone. */
export const Long = () => (
  <Wells
    wells={[
      {
        agent: agentSummary({
          preset: null,
          project: null,
          cwd: "/home/ada/src/experiments/2026/conflicts-without-a-reload/packages/merge-replay",
        }),
        theme: "dark",
      },
      {
        agent: agentSummary({
          label: "@conflicts-without-a-reload-or-a-prompt-4",
          harness: "codex",
        }),
        theme: "light",
      },
    ]}
  />
);
