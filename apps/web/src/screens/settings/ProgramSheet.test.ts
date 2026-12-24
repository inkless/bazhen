// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ProgramOffer } from "../../subjects/programs.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { ProgramSheet } from "./ProgramSheet.tsx";
import { listText, programOffer, programText, refused } from "../../subjects/programs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** Tells each observer on the page whether the end of the text is in sight. */
const sights = new Set<(isIntersecting: boolean) => void>();

beforeEach(() => {
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      readonly #tell: (isIntersecting: boolean) => void;
      constructor(seen: (entries: { isIntersecting: boolean }[]) => void) {
        this.#tell = (isIntersecting) => seen([{ isIntersecting }]);
      }
      observe() {
        sights.add(this.#tell);
      }
      disconnect() {
        sights.delete(this.#tell);
      }
    },
  );
});

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));
const scrollTo = (end: boolean) =>
  act(() => {
    for (const tell of sights) tell(end);
  });

const button = (name: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === name);
const press = async (name: string) => {
  act(() => button(name)?.click());
  await settle();
};
const canConfirm = () => button("Confirm")?.disabled === false;
const text = () => document.querySelector(".program-text")?.textContent;
const alerts = () => [...document.querySelectorAll("[role=alert]")].map((el) => el.textContent);

type Answers = Readonly<Record<string, () => unknown>>;

/** The sheet open over a daemon that answers as `answers` say, by the last word of the path. */
async function open(answers: Answers = {}, mayAct = true, name = "notify") {
  const all: Answers = { offer: () => programOffer(), ...answers };
  const fake = fakeSubjects((path) => all[path.split("/").at(-1) ?? ""]?.());
  const onOpenChange = vi.fn<(isOpen: boolean) => void>();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const draw = (allowed: boolean) => {
    const props = { name, mayAct: allowed, isOpen: true, onOpenChange };
    act(() => root.render(createElement(fake.Provide, null, createElement(ProgramSheet, props))));
  };
  draw(mayAct);
  await settle();
  const confirmed = () =>
    fake.sent.flatMap((sent) =>
      sent.type === "act" && sent.path.endsWith("/confirm") ? [sent.body] : [],
    );
  return { draw, confirmed, onOpenChange };
}

const OLD = programText("#!/bin/sh\none\ntwo\n");
const CHANGED = programOffer({ now: programText("#!/bin/sh\none\n2\n"), confirmed: OLD });

describe("the program sheet", () => {
  it("says what a list means, now and as it was confirmed, and nothing of a run", async () => {
    const offer = programOffer({
      name: "answers.toml",
      now: listText("two hours", "You are asked. After 2 hours the answer is no."),
      confirmed: listText("no limit", "You are asked until you answer."),
    });
    await open({ offer: () => offer }, true, "answers.toml");
    const said = [...document.querySelectorAll(".program-sheet > p")].map((p) => p.textContent);
    const facts = [...document.querySelectorAll("dt")].map((dt) => dt.textContent);
    expect([document.querySelector("h2")?.textContent, said, facts]).toEqual([
      "Who is asked",
      [
        "When an agent asks for permission:",
        "You are asked. After 2 hours the answer is no.",
        "What you confirmed before: You are asked until you answer.",
        "It holds for requests that come after you confirm it. Agents can edit this file, so read it before you confirm.",
      ],
      ["File"],
    ]);
  });

  it("lets a program be confirmed only once the end of its text was in sight", async () => {
    await open();
    const first = canConfirm();
    scrollTo(false);
    const above = canConfirm();
    scrollTo(true);
    const atEnd = canConfirm();
    scrollTo(false);
    expect([first, above, atEnd, canConfirm()]).toEqual([false, false, true, true]);
  });

  it("confirms the digest of the text it showed, then closes", async () => {
    const { confirmed, onOpenChange } = await open();
    scrollTo(true);
    await press("Confirm");
    expect([confirmed(), onOpenChange.mock.calls]).toEqual([
      [{ digest: "a".repeat(64) }],
      [[false]],
    ]);
  });

  it("shows what changed first, and the whole file when asked", async () => {
    await open({ offer: () => CHANGED });
    const lines = [...document.querySelectorAll<HTMLElement>(".program-line")].map(
      (line) => `${line.dataset["kind"]}:${line.lastElementChild?.textContent}`,
    );
    act(() =>
      [...document.querySelectorAll("label")]
        .find((label) => label.textContent === "Whole file")
        ?.querySelector("input")
        ?.click(),
    );
    expect([lines, text()]).toEqual([
      ["same:#!/bin/sh", "same:one", "removed:two", "added:2", "same:"],
      "#!/bin/sh\none\n2\n",
    ]);
  });

  it("says what a path and a time limit were when only they changed", async () => {
    const now = { ...OLD, file: "/srv/notify", timeLimitSeconds: 1 };
    await open({ offer: () => programOffer({ now, confirmed: OLD }) });
    const facts = [...document.querySelectorAll("dd")].map((fact) => fact.textContent);
    expect([facts, text(), button("Confirm") !== undefined]).toEqual([
      ["/srv/notify (was ~/bin/notify)", "1 second (was 10 seconds)"],
      OLD.text,
      true,
    ]);
  });

  it("shows the whole text, and why it can't be compared, when what was confirmed was altered", async () => {
    await open({ offer: () => programOffer({ now: OLD, altered: true }) });
    const said = document.querySelector(".program-sheet")?.textContent;
    expect([text(), button("Confirm") !== undefined]).toEqual([OLD.text, true]);
    expect(said).toContain("there is nothing to compare this with");
  });

  it("only shows a program that is confirmed as it is", async () => {
    await open({ offer: () => programOffer({ now: OLD, confirmed: OLD }) });
    expect([text(), button("Confirm")]).toEqual([OLD.text, undefined]);
  });

  it("shows the new text, to be read again, when the file changed meanwhile", async () => {
    const offers: ProgramOffer[] = [programOffer(), programOffer({ now: OLD })];
    const { onOpenChange } = await open({
      offer: () => offers.shift(),
      confirm: () => {
        throw refused("conflict", "notify changed");
      },
    });
    scrollTo(true);
    await press("Confirm");
    expect([text(), canConfirm(), alerts(), onOpenChange.mock.calls]).toEqual([
      OLD.text,
      false,
      ["The file changed while you were reading. Read it again."],
      [],
    ]);
  });

  it("has a browser that may not act pair in place of Confirm, until it may", async () => {
    const { draw } = await open({}, false);
    scrollTo(true);
    const before = [button("Confirm"), document.querySelector("form")];
    await press("Pair this browser");
    const asked = document.querySelector("form h3")?.textContent;
    draw(true);
    expect([before, asked, document.querySelector("form"), canConfirm()]).toEqual([
      [undefined, null],
      "Pair this browser",
      null,
      true,
    ]);
  });

  it("says why a program wasn't confirmed, and stays open", async () => {
    const { onOpenChange } = await open({
      confirm: () => {
        throw refused("forbidden", "pair this browser first");
      },
    });
    scrollTo(true);
    await press("Confirm");
    expect([alerts(), onOpenChange.mock.calls]).toEqual([["pair this browser first"], []]);
  });

  it("says why a program couldn't be read, and reads it again on Retry", async () => {
    const answers = [
      () => {
        throw new Error("The daemon is down");
      },
      () => programOffer(),
    ];
    await open({ offer: () => answers.shift()?.() });
    const said = document.querySelector(".error-state-message")?.textContent;
    await press("Retry");
    expect([said, text()]).toEqual(["The daemon is down", programOffer().now.text]);
  });
});
