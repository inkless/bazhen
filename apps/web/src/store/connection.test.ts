import { describe, expect, it } from "vitest";
import { createConnection } from "./connection.ts";
import { fakeStores } from "./stores.fixture.ts";

type Fake = ReturnType<typeof fakeStores>;

/** A connection over a fake client, with what it said after each step. */
function steps(...say: ((fake: Fake) => void)[]) {
  const fake = fakeStores();
  const seen = [fake.stores.connection.current()];
  for (const step of say) {
    step(fake);
    seen.push(fake.stores.connection.current());
  }
  return seen;
}

const at = (link: string, anotherBuild = false) => ({
  link,
  stillRefused: false,
  unpairedAs: "new",
  anotherBuild,
  newPage: null,
  checking: null,
  served: null,
  computer: null,
});

describe("createConnection", () => {
  it("is connecting until the client first says, and unreached, not down, until it is first up", () => {
    const fake = fakeStores();
    const connection = createConnection({ ...fake.client, isUp: () => false });
    const seen = [connection.current()];
    for (const step of [fake.down, fake.up, fake.down]) {
      step();
      seen.push(connection.current());
    }
    expect(seen).toEqual([at("connecting"), at("unreached"), at("up"), at("down")]);
  });

  it("keeps what the person calls the computer through a drop, until its health says otherwise", () => {
    const named = steps(
      (f) => f.computer("Mac"),
      (f) => f.down(),
      (f) => f.computer(null),
    );
    expect(named.map(({ computer }) => computer)).toEqual([null, "Mac", "Mac", null]);
  });

  it("goes down when the socket drops, and up when it opens again", () => {
    expect(
      steps(
        (f) => f.down(),
        (f) => f.up(),
      ),
    ).toEqual([at("up"), at("down"), at("up")]);
  });

  it("stays unpaired as a refused socket closes, until a socket opens", () => {
    expect(
      steps(
        (f) => f.unpair(),
        (f) => f.down(),
        (f) => f.up(),
      ),
    ).toEqual([at("up"), at("unpaired"), at("unpaired"), at("up")]);
  });

  it("is connecting again once an unpaired browser pairs, then up, or unreached if no socket opens", () => {
    const paired = [(f: Fake) => f.unpair(), (f: Fake) => f.pair()];
    expect([steps(...paired, (f) => f.up()), steps(...paired, (f) => f.down())]).toEqual([
      [at("up"), at("unpaired"), at("connecting"), at("up")],
      [at("up"), at("unpaired"), at("connecting"), at("unreached")],
    ]);
  });

  it("says a browser is still refused when it paired and no socket opened since, until one does", () => {
    const seen = steps(
      (f) => f.unpair(),
      (f) => f.pair(),
      (f) => f.down(),
      (f) => f.unpair(),
      (f) => f.up(),
      (f) => f.unpair(),
    );
    expect(seen.map(({ link, stillRefused }) => [link, stillRefused])).toEqual([
      ["up", false],
      ["unpaired", false],
      ["connecting", false],
      ["unreached", false],
      ["unpaired", true],
      ["up", false],
      ["unpaired", false],
    ]);
  });

  it("keeps word of another build through every change of the socket", () => {
    expect(
      steps(
        (f) => f.anotherBuild(true),
        (f) => f.down(),
        (f) => f.up(),
      ),
    ).toEqual([at("up"), at("up", true), at("down", true), at("up", true)]);
  });

  it("drops word of another build once the daemon is this page's build again", () => {
    expect(
      steps(
        (f) => f.anotherBuild(true),
        (f) => f.anotherBuild(false),
      ),
    ).toEqual([at("up"), at("up", true), at("up")]);
  });

  it("keeps where the daemon serves the app once that is said, through every change of the socket", () => {
    const address = "http://127.0.0.1:7900";
    const seen = steps(
      (f) => f.served(address),
      (f) => f.down(),
    );
    expect(seen).toEqual([
      at("up"),
      { ...at("up"), served: address },
      { ...at("down"), served: address },
    ]);
  });

  it("keeps the build of a newer page until the daemon serves this page's again", () => {
    const seen = steps(
      (f) => f.newPage("next"),
      (f) => f.down(),
      (f) => f.newPage(null),
    );
    expect(seen.map(({ link, newPage }) => [link, newPage])).toEqual([
      ["up", null],
      ["up", "next"],
      ["down", "next"],
      ["down", null],
    ]);
  });

  it("is checking a daemon it reached again, by how the link stood, until its health is in or it drops", () => {
    const cut = steps(
      (f) => f.open(),
      (f) => f.down(),
      (f) => f.open(),
      (f) => f.checked(),
      (f) => f.down(),
      (f) => f.open(),
      (f) => f.down(),
    );
    expect(cut.map(({ link, checking }) => [link, checking])).toEqual([
      ["up", null],
      ["up", null],
      ["down", null],
      ["up", "down"],
      ["up", null],
      ["down", null],
      ["up", "down"],
      ["down", null],
    ]);
  });

  it("wakes its watchers once a change, keeps its object until one, and stops when disposed", () => {
    const fake = fakeStores();
    const { connection } = fake.stores;
    let woken = 0;
    connection.watch(() => woken++);
    const before = connection.current();
    fake.up();
    const same = connection.current() === before;
    fake.down();
    fake.down();
    connection.dispose();
    fake.up();
    expect({ woken, same, link: connection.current().link }).toEqual({
      woken: 1,
      same: true,
      link: "down",
    });
  });
});
