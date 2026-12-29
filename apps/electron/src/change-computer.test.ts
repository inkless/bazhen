import { describe, expect, it } from "vitest";
import { type Asked, added, changed } from "./change-computer.ts";
import type { Kept } from "./computers.ts";

const BOX = `host_${"1".repeat(32)}`;
const MAC = `host_${"2".repeat(32)}`;
const kept: Kept = {
  destination: "my-box",
  daemonId: BOX,
  port: 7900,
  appId: "a".repeat(32),
  name: "dev box",
  door: 40_001,
  isRenamed: false,
};

/** A world where `daemonId` answers everywhere, by `name`, or no one does, for `why`; and who was called. */
function world(answer: { daemonId: string; name?: string } | { why: string }) {
  const called: string[] = [];
  const asked: Asked = {
    greets: (destination) => {
      called.push(destination);
      return Promise.resolve(
        "why" in answer
          ? answer
          : { greeting: { port: 7901, speaks: 1, ...answer, name: answer.name ?? null } },
      );
    },
    nameOf: (daemonId) => (daemonId === MAC ? "Mac" : undefined),
  };
  return { asked, called };
}
const adding = (destination: string, name: string | null = null) => ({
  destination,
  name,
  appId: "b".repeat(32),
});

const named = (name: string) => ({ name, destination: "my-box" });
const to = (destination: string) => ({ name: "basement", destination });

describe("adding a computer", () => {
  it("keeps one that answers, by its own name", async () => {
    const { asked } = world({ daemonId: BOX, name: "dev box" });
    expect(await added(adding("my-box", "ignored"), asked)).toEqual({
      kind: "keep",
      kept: { ...kept, port: 7901, appId: "b".repeat(32), door: null },
    });
  });

  it("asks for a name where it has none, offering its host, and takes the one given", async () => {
    const { asked } = world({ daemonId: BOX });
    expect([
      await added(adding("ssh://me@my-box"), asked),
      await added(adding("my-box", "\u202ebox"), asked),
    ]).toMatchObject([
      { kind: "unnamed", name: "my-box" },
      { kind: "keep", kept: { name: "box", isRenamed: false } },
    ]);
  });

  it("refuses one that is here already, and tells why no one answers in ssh's words", async () => {
    expect([
      await added(adding("mac"), world({ daemonId: MAC }).asked),
      await added(adding("gone"), world({ why: "ssh: no such host" }).asked),
    ]).toEqual([
      { kind: "refused", why: "That is Mac, which is here already." },
      { kind: "refused", why: "ssh: no such host" },
    ]);
  });

  it("never calls ssh with what it would read as an option", async () => {
    const { asked, called } = world({ daemonId: BOX, name: "dev box" });
    expect(await added(adding("-oProxyCommand=true"), asked)).toEqual({
      kind: "refused",
      why: "ssh takes no such name. Try it in a terminal first.",
    });
    expect(called).toEqual([]);
  });
});

describe("changing a computer", () => {
  it("calls no one for a new name, and goes by its own again where that is emptied", async () => {
    const { asked, called } = world({ why: "unreachable" });
    const renamed = { ...kept, name: "basement", isRenamed: true };
    expect([
      await changed(() => kept, named("basement"), asked),
      await changed(() => renamed, named(" "), asked),
      called,
    ]).toEqual([
      { kind: "keep", kept: renamed },
      { kind: "keep", kept: { ...renamed, isRenamed: false } },
      [],
    ]);
  });

  it("keeps a new address where the same Bazhen answers, with its id and its door", async () => {
    const { asked } = world({ daemonId: BOX, name: "dev box" });
    const typed = { name: "basement", destination: "me@my-box" };
    expect(await changed(() => kept, typed, asked)).toEqual({
      kind: "keep",
      kept: {
        ...kept,
        port: 7901,
        destination: "me@my-box",
        name: "basement",
        isRenamed: true,
      },
    });
  });

  it("changes nothing where another answers, none does, or ssh would read an option", async () => {
    const all = [
      await changed(() => kept, to("mac"), world({ daemonId: MAC }).asked),
      await changed(() => kept, to("x"), world({ daemonId: `host_${"3".repeat(32)}` }).asked),
      await changed(() => kept, to("gone"), world({ why: "ssh: no such host" }).asked),
      await changed(() => kept, to("-oProxyCommand=true"), world({ daemonId: BOX }).asked),
    ];
    expect(all).toEqual(
      [
        "Mac answers there, not dev box.",
        "Another Bazhen answers there, not dev box.",
        "ssh: no such host. Try again once that computer is on, or remove it and add it again.",
        "ssh takes no such name. Try it in a terminal first.",
      ].map((why) => ({
        kind: "refused",
        why: `Nothing was changed, and the old address is kept. ${why}`,
      })),
    );
  });

  it("changes nothing of one that was removed while it was called", async () => {
    const there: (Kept | undefined)[] = [kept, undefined];
    const { asked } = world({ daemonId: BOX, name: "dev box" });
    const typed = { name: "dev box", destination: "me@my-box" };
    expect(await changed(() => there.shift(), typed, asked)).toEqual({ kind: "given_up" });
  });
});
