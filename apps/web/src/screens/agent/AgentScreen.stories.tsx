import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import type { Serve } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { AgentPanel } from "./AgentPanel.tsx";
import { AgentScreen, type AgentScreenProps } from "./AgentScreen.tsx";
import { NOW, agentBody, wireCard, wireId, wireMessage, wireShell } from "./agent.fixture.ts";

export default { title: "Agent screen", component: AgentScreen } satisfies StoryMeta;

const ID = wireId("agent", 1);

/** The screen beside its Details, as a large window has them. */
function Shown({
  serve,
  screen = "> Reading the replay step.\r\n",
  size = "large",
}: {
  serve: Serve;
  screen?: string;
  size?: AgentScreenProps["size"];
}) {
  const [streams] = useState(() => fakeStreams({ screen }));
  return (
    <FakeApp serve={serve} answer={() => ({ messages: [] })}>
      <StreamsContext value={streams}>
        <div style={{ display: "flex", flexWrap: "wrap", minHeight: 420 }}>
          <div
            style={{
              display: "flex",
              flexDirection: "column",
              flex: "1 1 320px",
              minWidth: 0,
              height: 420,
            }}
          >
            <AgentScreen id={ID} size={size} now={NOW} />
          </div>
          <div style={{ flex: "0 1 372px" }}>
            <AgentPanel id={ID} now={NOW} />
          </div>
        </div>
      </StreamsContext>
    </FakeApp>
  );
}

/** At work, with a shell and messages. */
export const Running = () => (
  <Shown
    serve={() => ({
      body: agentBody({ shells: [wireShell(1, "pnpm dev")], messages: [wireMessage(1)] }),
    })}
  />
);

/** The same on a phone, where its shell is a tab. */
export const OnAPhone = () => (
  <Shown
    size="compact"
    serve={() => ({ body: agentBody({ shells: [wireShell(1, "pnpm dev")] }) })}
  />
);

/** Still starting, held by a dialog only the person can answer, in its terminal. */
export const Held = () => (
  <Shown
    screen={"Do you trust the files in this folder?\r\n\r\n> 1. Yes, proceed\r\n  2. No, exit\r\n"}
    serve={() => ({
      body: agentBody({ card: wireCard({ state: "starting", commands: ["close", "signal"] }) }),
    })}
  />
);

/** Lost, to be relaunched or removed. */
export const Lost = () => (
  <Shown
    serve={() => ({
      body: agentBody({
        card: wireCard({
          state: "lost",
          terminalId: null,
          terminalState: null,
          commands: ["close", "relaunch"],
        }),
      }),
    })}
  />
);

/** An address of no agent. */
export const Missing = () => <Shown serve={() => ({ gone: "not_found" })} />;

/** The daemon can't build the view now. */
export const Unavailable = () => <Shown serve={() => ({ gone: "unavailable" })} />;
