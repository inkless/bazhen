import { Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { configBody } from "../../subjects/config.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { ConfigFile } from "./ConfigFile.tsx";

export default { title: "Config file", component: ConfigFile } satisfies StoryMeta;

type Body = ReturnType<typeof configBody>;

const Section = ({ body }: { body: Body }) => (
  <FakeApp serve={() => ({ body })} answer={() => ({ applied: true })}>
    <div className="settings-body">
      <ConfigFile />
    </div>
  </FakeApp>
);

/** The section at the width Settings gives it, once a daemon has served `body`. */
const Served = ({ body }: { body: Body }) => (
  <ShownOnce selector="button">
    <Section body={body} />
  </ShownOnce>
);

/** The same after Reload is pressed and answered. */
const Reload = ({ body }: { body: Body }) => (
  <Pressed names={["Reload config.toml"]} until="[role=status] p">
    <Section body={body} />
  </Pressed>
);

/** Before anything was pressed. */
export const BeforeAReload = () => <Served body={configBody([])} />;

/** After Reload, with nothing left to say of the file. */
export const Reloaded = () => <Reload body={configBody([])} />;

/** After Reload, with changes that wait. */
export const AfterARestart = () => <Reload body={configBody([], ["daemon.port", "web.pairing"])} />;

/** One mistake. */
export const OneMistake = () => (
  <Served body={configBody([{ line: 12, setting: "memory.remind_at" }])} />
);

/** Two mistakes, one in a setting and one a key that isn't a setting. */
export const Mistakes = () => (
  <Served
    body={configBody([
      { line: 12, setting: "memory.remind_at" },
      { line: 14, setting: null },
    ])}
  />
);

/** A file that couldn't be read, of which nothing more is known. */
export const Unreadable = () => <Served body={configBody([], [], { unread: true })} />;

/** In a browser that isn't paired, which has no button. */
export const Unpaired = () => <Section body={configBody([], [], { mayReload: false })} />;
