import type { ViewBody } from "@bazhen/protocol/web";
import { rowsBody } from "../../shell/projects.fixture.ts";
import { computersBody } from "../../subjects/computers.fixture.ts";
import { configBody } from "../../subjects/config.fixture.ts";
import { pluginsBody } from "../../subjects/plugins.fixture.ts";
import { programsBody } from "../../subjects/programs.fixture.ts";
import type { Serve } from "../../subjects/subjects.fixture.ts";
import { updatesBody } from "../../subjects/updates.fixture.ts";
import { needsBody } from "../needs-you/needs.fixture.ts";

/** Every view the Settings page waits for, with nothing in it. */
const EMPTY: Readonly<Record<string, ViewBody>> = {
  config: configBody([]),
  "work.projects": rowsBody([]),
  plugins: pluginsBody([]),
  programs: programsBody([]),
  needs_you: needsBody([]),
  computers: computersBody([]),
  keys: { fields: { problemCount: 0, keysFileLeft: false }, lists: {} },
  updates: updatesBody(null),
};

/** Answers each of them, those in `bodies` with what is there; one that is undefined there stays unread. */
export const serveSettings =
  (bodies: Readonly<Record<string, ViewBody | undefined>> = {}): Serve =>
  ({ view }) => {
    const body = view in bodies ? bodies[view] : EMPTY[view];
    return body === undefined ? undefined : { body };
  };
