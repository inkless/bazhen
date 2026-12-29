import { Component, useEffect, type ReactNode } from "react";
import type { Scheme } from "@bazhen/web-ui/token-sheet.ts";
import type { Story } from "./gallery.ts";
import { SchemeContext } from "@bazhen/web-ui/story-kit.tsx";

/** What the page's `<html>` says once a story has drawn, or failed to: what tests wait for. */
const markStory = (state: "ready" | "failed") => {
  document.documentElement.dataset["story"] = state;
};

function Ready({ children }: { children: ReactNode }) {
  useEffect(() => markStory("ready"), []);
  return children;
}

/**
 * Why nothing is shown that was asked for. Tests find it by its class: a story may show an alert of
 * its own, as a failure toast does.
 */
export function Failed({ children }: { children: ReactNode }) {
  useEffect(() => markStory("failed"), []);
  return (
    <p role="alert" className="gallery-failed">
      {children}
    </p>
  );
}

type Caught = { error: Error | undefined };

class Boundary extends Component<{ children: ReactNode }, Caught> {
  override state: Caught = { error: undefined };

  static getDerivedStateFromError(error: unknown): Caught {
    return { error: error instanceof Error ? error : new Error(String(error)) };
  }

  override render() {
    const { error } = this.state;
    if (error === undefined) return this.props.children;
    return <Failed>The story threw: {error.message}</Failed>;
  }
}

/** A story drawn in a scheme, its error shown in its place if it throws. */
export function StoryCanvas({ story, scheme }: { story: Pick<Story, "render">; scheme: Scheme }) {
  const { render: Render } = story;
  return (
    <SchemeContext value={scheme}>
      <Boundary>
        <Ready>
          <Render />
        </Ready>
      </Boundary>
    </SchemeContext>
  );
}
