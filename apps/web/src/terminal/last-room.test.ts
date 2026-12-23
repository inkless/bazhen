// @vitest-environment happy-dom
import { expect, it } from "vitest";
import { lastRoomReader } from "./last-room.fixture.ts";
import { keepLastRoom } from "./last-room.ts";
import { fakeStreams } from "./terminal.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it("reads the latest room of its own page's terminals, and none before one was shown", () => {
  const [page, other] = [fakeStreams({ screen: "" }), fakeStreams({ screen: "" })];
  const lastRoom = lastRoomReader(page);
  const before = lastRoom();
  keepLastRoom(page, { cols: 132, rows: 43 });
  keepLastRoom(page, { cols: 90, rows: 30 });
  expect([before, lastRoom(), lastRoomReader(other)(), lastRoomReader(null)()]).toEqual([
    undefined,
    { cols: 90, rows: 30 },
    undefined,
    undefined,
  ]);
});
