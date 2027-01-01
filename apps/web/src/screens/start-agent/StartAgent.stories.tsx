import { AgentColor } from "@bazhen/protocol/web";
import { Overlaid, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect } from "react";
import { ProjectsProvider, useProjects } from "../../shell/project.tsx";
import { type Listed, projectsBody, rowsBody } from "../../shell/projects.fixture.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { wireId } from "../agent/agent.fixture.ts";
import { FakeApp, type FakeAppProps } from "../app.fixture.tsx";
import { StartAgent } from "./StartAgent.tsx";

export default {
  title: "Start an agent",
  component: StartAgent,
  overlay: true,
} satisfies StoryMeta;

const PRESETS = presetsAnswer([
  {
    ...LEAD,
    description: "Runs a body of work through other agents and delivers it whole.",
  },
  presetDefinition("worker", {
    description: "Does one task within its brief, plan first, and reports when done.",
  }),
  presetDefinition("reviewer", {
    description:
      "Reviews a change against its brief and the project's standards, and changes nothing.",
  }),
]);

const MODELS = {
  models: [
    {
      id: "opus",
      name: "Opus",
      description: "For complex work",
      efforts: ["low", "medium", "high", "xhigh", "max"],
    },
    {
      id: "sonnet",
      name: "Sonnet",
      description: "For everyday tasks",
      efforts: ["low", "medium", "high"],
    },
    { id: "haiku", name: "Haiku", description: "For quick answers" },
  ],
};

const PAST = {
  sessions: [
    {
      id: "0190a000-0000-7000-8000-000000000001",
      title: "Move the parser's fuzz targets into a crate of their own",
      updatedAt: new Date(Date.now() - 2 * 3_600_000).toISOString(),
      heldBy: null,
    },
  ],
};

function answer(path: string) {
  if (path === "/v1/launchers") return { launchers: [], problem: null };
  if (path === "/v1/presets") return PRESETS;
  if (path.endsWith("/models")) return MODELS;
  if (path.startsWith("/v1/harnesses/")) return PAST;
  return Promise.reject(new Error("no daemon"));
}

const folder = (path: string) => ({
  id: `dir_${path}`,
  folder: path,
  usedAt: "2026-12-20T10:00:00Z",
});

const FOLDERS = {
  fields: { folderCount: 2, tooLongCount: 0 },
  lists: {
    folders: [
      folder("/home/ana/src/lark/packages/protocol/src/generated"),
      folder("/home/ana/src/lark"),
    ],
  },
};

/** Presses what each of `selectors` finds in turn, once the form is drawn. */
function Pressed({ selectors, children }: { selectors: string; children: ReactNode }) {
  useEffect(() => {
    let frame = 0;
    // One to a frame, so each is drawn before the next; cancelled, or strict mode would press twice.
    const press = ([selector, ...rest]: readonly string[]) => {
      if (selector === undefined) return;
      frame = requestAnimationFrame(() => {
        const found = document.querySelector<HTMLElement>(selector);
        found?.click();
        press(found === null ? [selector, ...rest] : rest);
      });
    };
    press(selectors.split(", "));
    return () => cancelAnimationFrame(frame);
  }, [selectors]);
  return children;
}

/** The dialog, once the projects are read where they will be: it opens on the current one. */
function Dialog({ isServed, asks }: { isServed: boolean; asks: boolean }) {
  const { isRead, current } = useProjects();
  if (isServed && !isRead) return null;
  return (
    <StartAgent
      isOpen
      onOpenChange={() => undefined}
      onStarted={() => undefined}
      onRead={() => undefined}
      isAside={false}
      project={asks ? undefined : current}
      asksProject={asks}
    />
  );
}

type OpenedProps = Pick<FakeAppProps, "serve" | "answer"> & {
  /** Whether it asks for the project, as it does with all of them shown and no agent open. */
  asks?: boolean;
};

const Opened = ({ serve, answer: answered = answer, asks = false }: OpenedProps) => (
  <FakeApp answer={answered} presets={null} {...(serve === undefined ? {} : { serve })}>
    <ProjectsProvider>
      <Overlaid>
        <Dialog isServed={serve !== undefined} asks={asks} />
      </Overlaid>
    </ProjectsProvider>
  </FakeApp>
);

/** As it opens: Start waits for a directory. */
export const Empty = () => <Opened />;

const PROJECTS: readonly Listed[] = [[1, "lark"], "none", [2, "fernhill"]];

const serving =
  (projects: readonly Listed[]): NonNullable<FakeAppProps["serve"]> =>
  ({ view }) => {
    if (view === "recent_folders") return { body: FOLDERS };
    if (view === "work.projects") return { body: rowsBody(projects) };
    return view === "agents" ? { body: projectsBody([["lark", [1]]]) } : undefined;
  };

const serveFolders = serving(PROJECTS);

/** With the list of projects open, No project in its place among them. */
export const Projects = () => (
  <Pressed selectors=".start-agent-project button">
    <Opened serve={serveFolders} />
  </Pressed>
);

/** Asking for the project first: the list is open, and Start waits for one. */
export const AsksProject = () => <Opened serve={serveFolders} asks />;

const serveLong = serving([
  [1, "lark", "/home/ana/.local/share/bazhen/notebook/projects/field-notes"],
]);

/** In a project whose folder is too long for one line beside Change. */
export const LongFolder = () => <Opened serve={serveLong} />;

/** Changing the folder of a project, with the folders used lately offered. */
export const Recent = () => (
  <Pressed selectors=".start-agent-where button">
    <Opened serve={serveFolders} />
  </Pressed>
);

const TESTER = presetDefinition("tester", {
  description: "Tries a change as a person would, and says what broke.",
  icon: "flask",
  color: AgentColor.enum.cyan,
  source: "user",
});

/** With a preset of the person's own, whose file gives it an icon and a color. */
export const OwnPreset = () => (
  <Opened
    answer={(path) =>
      path === "/v1/presets" ? presetsAnswer([...PRESETS.presets, TESTER]) : answer(path)
    }
  />
);

/** While the presets are read: Standard and Minimal can be started meanwhile. */
export const PresetsReading = () => (
  <Opened
    answer={(path) => (path === "/v1/presets" ? new Promise(() => undefined) : answer(path))}
  />
);

const BUSY = Object.assign(new Error("too busy"), {
  problem: { code: "unavailable", message: "Bazhen is too busy to answer right now." },
});

/** Once the presets couldn't be read, with a button that reads them again. */
export const PresetsFailed = () => (
  <ShownOnce selector=".start-agent-problem">
    <Opened answer={(path) => (path === "/v1/presets" ? Promise.reject(BUSY) : answer(path))} />
  </ShownOnce>
);

/** With More unfolded, over a folder that has a past conversation. */
export const More = () => (
  <Pressed selectors=".start-agent-more > button">
    <Opened serve={serveFolders} />
  </Pressed>
);

const launcher = (name: string, over: object = {}) => ({
  name,
  harness: "claude-code",
  command: ["wrapper", "claude"],
  models: ["some-model"],
  remote: false,
  started: "no",
  digest: "a".repeat(64),
  problem: null,
  ...over,
});

const LAUNCHERS = {
  launchers: [
    launcher("claude-gateway"),
    launcher("old-gateway", {
      command: ["old-wrapper", "claude"],
      problem: "old-wrapper isn't on the PATH agents start with",
    }),
  ],
  problem: null,
};

const DEFAULTS = {
  launchers: [],
  harnesses: [
    { harness: "claude-code", model: "claude-opus-5-6[1m]", effort: "high", models: ["fable"] },
  ],
  problem: null,
};

/** Where config.toml names what new sessions of Claude Code start on. */
export const HarnessDefault = () => (
  <Pressed selectors=".start-agent-more > button">
    <Opened
      serve={serveFolders}
      answer={(path) => (path === "/v1/launchers" ? DEFAULTS : answer(path))}
    />
  </Pressed>
);

/** With the list of what to start with open: the harnesses, then launchers, one of which can't be. */
export const StartsWith = () => (
  <Pressed selectors=".start-agent-with button">
    <Opened
      serve={serveFolders}
      answer={(path) => (path === "/v1/launchers" ? LAUNCHERS : answer(path))}
    />
  </Pressed>
);

/** What opens the list of what to start with, and picks its row `n`. */
const picks = (n: number) => `.start-agent-with button, .select-item:nth-child(${n})`;

/** With a launcher picked that nobody has started an agent through. */
export const Launcher = () => (
  <Pressed selectors={`.start-agent-more > button, ${picks(4)}`}>
    <Opened
      serve={serveFolders}
      answer={(path) => (path === "/v1/launchers" ? LAUNCHERS : answer(path))}
    />
  </Pressed>
);

/** With a launcher picked that config.toml gives a model and an effort, which Default names. */
export const LauncherDefault = () => (
  <Pressed selectors={`.start-agent-more > button, ${picks(4)}`}>
    <Opened
      serve={serveFolders}
      answer={(path) =>
        path === "/v1/launchers"
          ? {
              launchers: [
                launcher("gateway", {
                  models: ["maker-big-5", "maker-small-5"],
                  model: "maker-big-5",
                  effort: "high",
                  started: "yes",
                }),
              ],
              problem: null,
            }
          : answer(path)
      }
    />
  </Pressed>
);

const minutesAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

const there = (id: string, title: string, where: string, minutes: number, over: object = {}) => ({
  id,
  title,
  folder: where,
  updatedAt: minutesAgo(minutes),
  working: false,
  heldBy: null,
  ...over,
});

const SESSIONS_THERE = {
  box: null,
  repositories: ["/work/lark", "/work/fernhill"],
  sessions: [
    there("ses_1", "Fix the login page", "/work/lark", 1, { working: true }),
    there("ses_2", "Tidy the invoice export", "/work/lark", 9, { heldBy: wireId("agent", 1) }),
    there("ses_3", "Upgrade the date library", "/work/lark/packages/web", 14 * 60),
    there(
      "ses_4",
      "Find why the nightly import takes twice as long since the last release",
      "/work/fernhill",
      9 * 24 * 60,
    ),
  ],
};

const MODELS_THERE = {
  models: [
    { id: "maker/big", name: "maker/big", description: null, efforts: ["low", "high"] },
    { id: "maker/small", name: "maker/small", description: null },
  ],
};

/** Answers with one launcher, of another computer, and what is there. */
const elsewhere =
  (
    started: "yes" | "no",
    sessions: () => unknown = () => SESSIONS_THERE,
    connection: object = { state: "none" },
  ) =>
  (path: string) => {
    if (path === "/v1/launchers") {
      const command = ["devbox-where"];
      const connect = ["devbox-up"];
      const own = { models: [], model: "maker/big", effort: "high" };
      const over = { harness: "opencode", command, connect, ...own, remote: true, started };
      return { launchers: [launcher("devbox", over)], problem: null };
    }
    if (!path.startsWith("/v1/launchers/")) return answer(path);
    if (path.endsWith("/connect")) return connection;
    return path.includes("/models?") ? MODELS_THERE : sessions();
  };

/** With a launcher of another computer nobody has started: nothing is asked there before Look. */
export const Connect = () => (
  <Pressed selectors={picks(4)}>
    <Opened serve={serveFolders} answer={elsewhere("no")} />
  </Pressed>
);

/** A new session on another computer, in the repository of the newest one there. */
export const NewThere = () => (
  <Pressed selectors={picks(4)}>
    <Opened serve={serveFolders} answer={elsewhere("yes")} />
  </Pressed>
);

/** The sessions on another computer, one of which an agent is on already. */
export const SessionsThere = () => (
  <Pressed selectors={`${picks(4)}, .start-agent-remote [role=tab]:last-child`}>
    <Opened serve={serveFolders} answer={elsewhere("yes")} />
  </Pressed>
);

const AWAY = Object.assign(new Error("away"), {
  problem: {
    code: "unavailable",
    message: "couldn't reach devbox. Its command said: sign in first: devbox-where login",
  },
});

/** Once the other computer couldn't be asked, with a button that asks again. */
export const Away = () => (
  <ShownOnce selector=".start-agent-remote .start-agent-problem">
    <Pressed selectors={picks(4)}>
      <Opened serve={serveFolders} answer={elsewhere("yes", () => Promise.reject(AWAY))} />
    </Pressed>
  </ShownOnce>
);

const ASLEEP = Object.assign(new Error("asleep"), {
  problem: {
    code: "not_connected",
    message: "devbox isn't connected. Its command said: the computer is off",
  },
});

const asleep = (connection?: object) => elsewhere("yes", () => Promise.reject(ASLEEP), connection);

/** Where there is no way to the other computer, which Connect opens. */
export const NotConnected = () => (
  <ShownOnce selector=".connect-launcher">
    <Pressed selectors={picks(4)}>
      <Opened serve={serveFolders} answer={asleep()} />
    </Pressed>
  </ShownOnce>
);

/** While the way there is being opened, for as long as that takes. */
export const Connecting = () => (
  <ShownOnce selector=".connect-launcher [role=status]">
    <Pressed selectors={picks(4)}>
      <Opened serve={serveFolders} answer={asleep({ state: "connecting", forSeconds: 80 })} />
    </Pressed>
  </ShownOnce>
);

const NO_BOX = { state: "failed", why: "Its command said: no computer is free, try again later" };

/** Once the way there couldn't be opened, with why. */
export const ConnectFailed = () => (
  <ShownOnce selector=".connect-launcher [role=alert]">
    <Pressed selectors={`${picks(4)}, .connect-launcher > .button`}>
      <Opened serve={serveFolders} answer={asleep(NO_BOX)} />
    </Pressed>
  </ShownOnce>
);

/** With opencode picked, whose Default is the person's own settings, and which has no past to go on from. */
export const Opencode = () => (
  <Pressed selectors={`.start-agent-more > button, ${picks(3)}`}>
    <Opened />
  </Pressed>
);

/** What opens the list of More's field `n`, the model's or the effort's, and picks its row `row`. */
const picksIn = (n: number, row: number) =>
  `.start-agent-options > :nth-child(${n}) button, .select-item:nth-child(${row})`;

/** With an effort picked for the model picked, which has more than the others. */
export const Effort = () => (
  <Pressed selectors={`.start-agent-more > button, ${picksIn(1, 2)}, ${picksIn(2, 6)}`}>
    <Opened serve={serveFolders} />
  </Pressed>
);

/** With an effort picked that the model picked since lacks. */
export const EffortDropped = () => (
  <Pressed
    selectors={`.start-agent-more > button, ${picksIn(1, 2)}, ${picksIn(2, 6)}, ${picksIn(1, 3)}`}
  >
    <Opened serve={serveFolders} />
  </Pressed>
);

/** With permissions picked that the harness chosen since lacks. */
export const Dropped = () => (
  <Pressed selectors={`.start-agent-more > button, [value="plan"], ${picks(2)}`}>
    <Opened />
  </Pressed>
);
