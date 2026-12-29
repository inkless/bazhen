import { Overlaid, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useEffect, useRef } from "react";
import { FakeApp } from "../app.fixture.tsx";
import { OtherFolder } from "./OtherFolder.tsx";
import { usedBody } from "./shells.fixture.ts";

export default {
  title: "Other folder",
  component: OtherFolder,
  overlay: true,
} satisfies StoryMeta;

const USED = usedBody(["/home/dev/src/larkspur", "/home/dev/src/fernhill"]);

/** The dialog as it opens, with the folders used last. */
export const Opened = () => (
  <FakeApp serve={({ view }) => (view === "recent_folders" ? { body: USED } : undefined)}>
    <Overlaid>
      <OtherFolder isOpen onOpenChange={() => undefined} />
    </Overlaid>
  </FakeApp>
);

const NOT_THERE = { code: "invalid_request", message: "~/nowhere does not exist" };
const LOOK_EVERY_MS = 50;

const refuse = (path: string) =>
  path === "/v1/shells"
    ? new Promise(() => undefined)
    : Promise.reject(Object.assign(new Error(NOT_THERE.message), { problem: NOT_THERE }));

/** A folder that isn't there, typed and left. A shell asked for all the same is never answered. */
export const NotThere = () => {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const look = setInterval(() => {
      const input = box.current?.querySelector("input");
      if (input == null) return;
      clearInterval(look);
      // Past React's own setter on the element, which would hide the change from it.
      Reflect.set(HTMLInputElement.prototype, "value", "~/nowhere", input);
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
    }, LOOK_EVERY_MS);
    return () => clearInterval(look);
  }, []);
  return (
    <ShownOnce selector="[role=alert]">
      <div ref={box}>
        <FakeApp
          answer={refuse}
          serve={({ view }) => (view === "recent_folders" ? { body: USED } : undefined)}
        >
          <Overlaid>
            <OtherFolder isOpen onOpenChange={() => undefined} />
          </Overlaid>
        </FakeApp>
      </div>
    </ShownOnce>
  );
};
