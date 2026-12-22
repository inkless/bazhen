// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import type { StreamEnv } from "../client/terminal-stream.ts";
import { type LastRoom, keepLastRoom, useLastRoom } from "./last-room.ts";
import { StreamsContext } from "./streams.ts";
import { fakeStreams } from "./terminal.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** What a widget over `env` reads the last room with. */
function reader(env: StreamEnv | null): LastRoom {
  const read: LastRoom[] = [];
  const Probe = () => {
    read.push(useLastRoom());
    return null;
  };
  const root = createRoot(document.createElement("div"));
  act(() => root.render(createElement(StreamsContext, { value: env }, createElement(Probe))));
  act(() => root.unmount());
  const [first] = read;
  if (first === undefined) throw new Error("the probe never rendered");
  return first;
}

it("reads the latest room of its own page's terminals, and none before one was shown", () => {
  const [page, other] = [fakeStreams({ screen: "" }), fakeStreams({ screen: "" })];
  const lastRoom = reader(page);
  const before = lastRoom();
  keepLastRoom(page, { cols: 132, rows: 43 });
  keepLastRoom(page, { cols: 90, rows: 30 });
  expect([before, lastRoom(), reader(other)(), reader(null)()]).toEqual([
    undefined,
    { cols: 90, rows: 30 },
    undefined,
    undefined,
  ]);
});
