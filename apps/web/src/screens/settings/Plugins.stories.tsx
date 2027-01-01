import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import {
  confirmedPlugin,
  pluginChange,
  pluginPart,
  pluginRow,
  pluginsBody,
} from "../../subjects/plugins.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { Plugins } from "./Plugins.tsx";

export default { title: "Plugins", component: Plugins } satisfies StoryMeta;

/** The section at the width Settings gives it, over a daemon that serves `body`. */
const Served = ({ body }: { body: ReturnType<typeof pluginsBody> }) => (
  <FakeApp serve={() => ({ body })}>
    <ShownOnce selector=".plugins">
      <div className="settings-body">
        <Plugins isAsked={false} />
      </div>
    </ShownOnce>
  </FakeApp>
);

const FOLDER = "/home/me/.config/bazhen/plugins";
const RAN = { at: "2026-12-23T11:20:00.000Z", problem: null };
const GITHUB = {
  id: "github-links",
  title: "GitHub pull requests",
  folder: `${FOLDER}/github-links`,
};
const ALERT = {
  id: "alert",
  title: "Alert on my phone",
  folder: `${FOLDER}/alert`,
  parts: [pluginPart({ name: "alerts", run: "send.sh", timeLimitSeconds: 10, lastRun: RAN })],
};
const STATUS = {
  id: "status",
  title: "Status",
  folder: `${FOLDER}/status`,
  pages: ["website/status.html"],
  parts: [pluginPart({ name: "page", run: "status.py", timeLimitSeconds: 120 })],
};

/** None yet: where to put one. */
export const None = () => <Served body={pluginsBody([])} />;

/** One of each that a person meets every day: confirmed, changed, and new. */
export const Usual = () => (
  <Served
    body={pluginsBody(
      [
        confirmedPlugin(ALERT),
        confirmedPlugin({ ...GITHUB, state: "changed", changed: ["files"] }),
        pluginRow(),
        pluginRow(STATUS),
      ],
      [pluginChange({ id: "2", name: "alert" }), pluginChange({ name: "github-links" })],
    )}
  />
);

export const Waiting = () => <Served body={pluginsBody([pluginRow()])} />;

export const Confirmed = () => <Served body={pluginsBody([confirmedPlugin(ALERT)])} />;

/** Every kind of change at once, in one kept elsewhere. */
export const Changed = () => (
  <Served
    body={pluginsBody([
      confirmedPlugin({
        ...STATUS,
        state: "changed",
        changed: ["files", "folder", "leads_to", "pages"],
        leadsTo: "/home/me/work/status",
      }),
    ])}
  />
);

export const Missing = () => (
  <Served
    body={pluginsBody([
      confirmedPlugin({ ...ALERT, state: "missing", problem: "there is no plugins/alert" }),
    ])}
  />
);

/** Never confirmed, and confirmed before the mistake came in. */
export const Unusable = () => (
  <Served
    body={pluginsBody([
      pluginRow({
        id: "half-done",
        title: null,
        folder: `${FOLDER}/half-done`,
        parts: [],
        state: "unusable",
        problem: "it has no plugin.toml",
      }),
      confirmedPlugin({
        ...GITHUB,
        state: "unusable",
        problem:
          '"links.sh", which [links] runs, isn\'t marked as a program: make it one with chmod +x',
      }),
    ])}
  />
);

/** Stopped, and stopped with a mistake in its folder. */
export const Stopped = () => (
  <Served
    body={pluginsBody(
      [
        pluginRow({ ...ALERT, state: "stopped" }),
        pluginRow({
          ...GITHUB,
          state: "stopped",
          title: null,
          parts: [],
          problem: "plugin.toml: it has no title",
        }),
      ],
      [pluginChange({ name: "alert", stopped: true })],
    )}
  />
);

const OLD_API = "its plugin.toml is for api 0.1 and this Bazhen takes 0.2: see bazhen docs plugins";

/** Confirmed, and not run: for an `api` no longer taken, and changed in the database. */
export const WontRun = () => (
  <Served
    body={pluginsBody([
      confirmedPlugin({
        ...GITHUB,
        title: null,
        parts: [],
        state: "unusable",
        problem: OLD_API,
        wontRun: OLD_API,
      }),
      confirmedPlugin({
        wontRun: "Bazhen's record of what you confirmed was changed. Read it and confirm it again",
        parts: [],
      }),
    ])}
  />
);

/** How each part last ran: not yet, well, and badly, with what it said. */
export const LastRuns = () => (
  <Served
    body={pluginsBody([
      confirmedPlugin(STATUS),
      confirmedPlugin(ALERT),
      confirmedPlugin({
        parts: [
          pluginPart({
            lastRun: {
              at: RAN.at,
              problem:
                "it ended with exit code 1\nlinks.sh: /home/me/.config/jira-links is missing.\nWrite your email and token in it, as bazhen docs plugins says.",
            },
          }),
        ],
      }),
    ])}
  />
);

/** Two that want links a plugin before them by name wants too, and that one, which says nothing. */
export const LinksTwoWant = () => (
  <Served
    body={pluginsBody([
      confirmedPlugin({ ...GITHUB, parts: [pluginPart({ lastRun: RAN })] }),
      confirmedPlugin({
        id: "my-pulls",
        title: "My pull requests",
        folder: `${FOLDER}/my-pulls`,
        parts: [pluginPart({ behind: ["github-links"], lastRun: RAN })],
      }),
      confirmedPlugin({
        id: "work-links",
        title: "Everything at work",
        folder: `${FOLDER}/work-links`,
        parts: [pluginPart({ behind: ["github-links", "my-pulls"], lastRun: RAN })],
      }),
    ])}
  />
);

/** Two that send alerts, of which the first by name does. */
export const TwoSendAlerts = () => (
  <Served
    body={pluginsBody([
      confirmedPlugin({
        id: "desktop-alerts",
        title: "Alerts on this desktop",
        folder: `${FOLDER}/desktop-alerts`,
        parts: [
          pluginPart({ name: "alerts", run: "alert.sh", timeLimitSeconds: 10, lastRun: RAN }),
        ],
      }),
      confirmedPlugin({
        id: "phone-alerts",
        title: "Alerts on my phone",
        folder: `${FOLDER}/phone-alerts`,
        parts: [
          pluginPart({
            name: "alerts",
            run: "send.sh",
            timeLimitSeconds: 10,
            behind: ["desktop-alerts"],
          }),
        ],
      }),
    ])}
  />
);

/** What is wrong with the folder itself, one that isn't used, and more than are listed. */
export const FolderProblems = () => (
  <Served
    body={pluginsBody([pluginRow({ besideUnused: true, folder: "/srv/tickets" })], [], {
      problems: [
        "2 of the folders in plugins/ can't be used for their names: a name is 1 to 32 of a-z, 0-9 and -",
      ],
      more: 3,
    })}
  />
);

/** One with no page yet, and one of whose pages another makes. */
export const Pages = () => (
  <Served
    body={pluginsBody([
      confirmedPlugin({
        ...STATUS,
        id: "board",
        title: "Board",
        folder: `${FOLDER}/board`,
        parts: [pluginPart({ name: "page", run: "board.py", timeLimitSeconds: 60, lastRun: RAN })],
      }),
      confirmedPlugin({
        ...STATUS,
        id: "notes",
        title: "Notes",
        folder: `${FOLDER}/notes`,
        pages: [],
      }),
      confirmedPlugin({
        ...STATUS,
        pages: ["website/status.html", "website/week.html"],
        madeByOthers: [{ page: "website/status.html", plugin: "board" }],
        parts: [
          pluginPart({
            name: "page",
            run: "status.py",
            timeLimitSeconds: 120,
            lastRun: RAN,
          }),
        ],
      }),
    ])}
  />
);

/** What config.toml has for programs, which do nothing now: under Plugins, which took their place. */
export const ProgramsInConfig = () => (
  <Served
    body={pluginsBody([confirmedPlugin(ALERT)], [], {
      problems: [
        "[programs] in config.toml: it does nothing now: plugins took its place, for alerts and for labels on links. Delete these lines.",
      ],
    })}
  />
);

/** A path drawn letter by letter as it is: two spaces, and right-to-left letters. */
export const RightToLeft = () => (
  <Served body={pluginsBody([pluginRow({ folder: "/srv/\u05d0  /1/2/\u05d1" })])} />
);
