import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import {
  byItself,
  computerRow,
  computersBody,
  heldRow,
  turnedAwayRow,
} from "../../subjects/computers.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { MessageComputers } from "./MessageComputers.tsx";

export default { title: "MessageComputers", component: MessageComputers } satisfies StoryMeta;

/** The section at the width Settings gives it, over a daemon that serves `body`. */
const Served = ({ body }: { body: ReturnType<typeof computersBody> }) => (
  <FakeApp serve={() => ({ body })}>
    <ShownOnce selector=".programs">
      <div className="settings-body">
        <MessageComputers />
      </div>
    </ShownOnce>
  </FakeApp>
);

const connected = computerRow({
  state: "connected",
  isConnectedTo: true,
  computerId: wireId("host", 1),
  host: "mac.local",
});

/** One to connect, one connected, one that connects by itself, and one that can't be reached. */
export const Usual = () => (
  <Served
    body={computersBody([
      computerRow({ name: "devbox", ssh: "ada@devbox.example" }),
      connected,
      heldRow("unreachable", {
        name: "studio",
        ssh: "studio",
        waiting: 2,
        said: "ssh: connect to host studio port 22: Connection timed out",
      }),
      byItself(),
    ])}
  />
);

/** What only the person can mend. */
export const NeedsYou = () => (
  <Served
    body={computersBody([
      heldRow("not_let_in", {
        waiting: 1,
        said: "ada@mac.local: Permission denied (publickey,password).",
      }),
      heldRow("host_unknown", { name: "devbox", said: "Host key verification failed." }),
      heldRow("older_there", { name: "studio" }),
      heldRow("name_taken", { name: "laptop" }),
      heldRow("another_computer", {
        name: "mini",
        waiting: 2,
        instead: { id: wireId("host", 9), name: "Mini", host: "mini.local" },
      }),
      computerRow({ name: "tower", state: "changed", ssh: "tower-new", isConnectedTo: true }),
      computerRow({
        name: "typo",
        ssh: null,
        state: "unusable",
        problem: "ssh is missing",
      }),
    ])}
  />
);

/** Entries whose computer says it is another one here: one connected, and one that connects by itself. */
export const SaysItIsAnother = () => (
  <Served
    body={computersBody([
      computerRow({
        name: "devbox",
        ssh: "ada@devbox.example",
        state: "connected",
        isConnectedTo: true,
        computerId: wireId("host", 5),
        host: "devbox.local",
      }),
      heldRow("another_computer", {
        computerId: null,
        host: null,
        instead: { id: wireId("host", 5), name: "Devbox", host: "devbox.local" },
      }),
      heldRow("another_computer", {
        name: "studio",
        computerId: null,
        host: null,
        instead: { id: wireId("host", 2), name: "Laptop", host: "laptop.local" },
      }),
      byItself(),
    ])}
  />
);

/** One that connects by itself and isn't there now, and one refused as it goes by the same name. */
export const NotLetIn = () => (
  <Served body={computersBody([byItself({ state: "away", waiting: 1 })], [turnedAwayRow()])} />
);

/** On a device that may only look. */
export const NotPaired = () => (
  <Served
    body={computersBody([computerRow({ name: "devbox" }), connected], [], { mayAct: false })}
  />
);

export const TableProblem = () => (
  <Served body={computersBody([], [], { problem: "computers isn't a table" })} />
);
