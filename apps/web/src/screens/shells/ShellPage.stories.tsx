import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import type { Serve } from "../../subjects/subjects.fixture.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { ShellPage } from "./ShellPage.tsx";
import { NOW, shellBody, wireId } from "./shells.fixture.ts";

export default { title: "Shell page", component: ShellPage } satisfies StoryMeta;

/** The page of one shell, over a daemon that answers as `serve` says. */
function Page({ serve }: { serve: Serve }) {
  const [streams] = useState(() => fakeStreams({ screen: "$ pnpm dev\r\n  ready in 312 ms\r\n" }));
  return (
    <FakeApp serve={serve}>
      <ProjectsProvider>
        <StreamsContext value={streams}>
          <div style={{ display: "flex", flexDirection: "column", height: "80vh" }}>
            <ShellPage id={wireId("term", 1)} now={NOW} />
          </div>
        </StreamsContext>
      </ProjectsProvider>
    </FakeApp>
  );
}

/** A shell at work, in its terminal. */
export const Running = () => <Page serve={() => ({ body: shellBody(1, { busy: true }) })} />;

/** A shell that lost its terminal, with what can be done. */
export const Lost = () => (
  <Page serve={() => ({ body: shellBody(1, { state: "lost", retypeable: true }) })} />
);

/** An address whose shell has been closed. */
export const Closed = () => <Page serve={() => ({ gone: "not_found" })} />;
