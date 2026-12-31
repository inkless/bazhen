// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { type ReactNode, act, createElement, memo } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import { StoresContext } from "../store/hooks.ts";
import { fakeStores } from "../store/stores.fixture.ts";
import {
  type NeedActions,
  type NeedRow,
  type NeedsYou,
  useNeedActions,
  useNeedRow,
  useNeedsYou,
} from "./needs-you.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const MESSAGE = `msg_${"0".repeat(12)}7${"0".repeat(3)}8${"0".repeat(15)}`;

/** What the daemon answers an action: a message for a reply or a resend, as theirs carry one. */
function answer(path: string) {
  return /\/(?:reply|resend)$/.test(path) ? { eventIds: [], messageId: MESSAGE } : { eventIds: [] };
}

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** Renders under stores fed by a fake client, in a page of its own. */
function mount() {
  const fake = fakeStores(answer);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const render = (node: ReactNode) =>
    act(() => root.render(createElement(StoresContext, { value: fake.stores }, node)));
  return { fake, render };
}

const row = (id: string, summary: string) => ({
  actions: [],
  agentId: null,
  agentLabel: null,
  agentShortLabel: null,
  answersInTerminal: false,
  agentPlace: "here",
  refusesAt: null,
  unanswered: false,
  closeText: null,
  closedAt: null,
  detail: null,
  id,
  kind: "permission",
  label: "Approval",
  openedAt: "2026-12-01T10:00:00Z",
  project: null,
  reopenable: false,
  source: "attention",
  summary,
  summaryCut: false,
  openedEvent: 5,
  tone: "attention",
});

const BODY: ViewBody = {
  fields: {
    closedCount: 4,
    openCount: 7,
    openings: [9, 5],
    unansweredAt: ["2026-12-20T03:10:00Z"],
    approverOn: true,
  },
  lists: {
    open: [row("a", "Allow Bash"), row("b", "Allow Edit"), row("c", "Allow Read")],
    closed: [],
  },
};

const openOf = (needs: Async<NeedsYou> | undefined): readonly NeedRow[] =>
  needs?.status === "ready" ? needs.data.open : [];

function Seen({ seen, closed }: { seen: Async<NeedsYou>[]; closed: number }) {
  seen.push(useNeedsYou(closed));
  return null;
}

const Item = memo(function Item({ need, renders }: { need: NeedRow; renders: string[] }) {
  renders.push(need.id);
  return null;
});

function Inbox({ renders }: { renders: string[] }) {
  renders.push("list");
  return openOf(useNeedsYou()).map((need) => createElement(Item, { key: need.id, need, renders }));
}

function Need({ id, closed, renders }: { id: string; closed: number; renders: string[] }) {
  renders.push(`${id}:${useNeedRow(id, closed)?.summary ?? "none"}`);
  return null;
}

function Actions({ held }: { held: NeedActions[] }) {
  held.push(useNeedActions());
  return null;
}

describe("useNeedsYou", () => {
  it("holds what needs the person: the open rows, the closed ones, and how many are closed", () => {
    const { fake, render } = mount();
    const seen: Async<NeedsYou>[] = [];
    render(createElement(Seen, { seen, closed: 2 }));
    act(() => fake.view(1, BODY));
    expect([seen[0], fake.opened(1).args, seen.at(-1)]).toEqual([
      { status: "loading" },
      { closed: 2 },
      {
        status: "ready",
        stale: false,
        data: {
          openCount: 7,
          openings: [9, 5],
          closedCount: 4,
          unansweredAt: BODY.fields.unansweredAt,
          approver: {
            isOn: true,
            by: null,
            harness: "claude-code",
            problem: null,
            file: "prompts/approver.md",
          },
          notebook: null,
          open: BODY.lists.open,
          closed: [],
        },
      },
    ]);
  });

  it("gives no closed count for one it can't read, and logs it", () => {
    const { fake, render } = mount();
    const seen: Async<NeedsYou>[] = [];
    render(createElement(Seen, { seen, closed: 0 }));
    act(() => fake.view(1, { ...BODY, fields: { closedCount: "4" } }));
    expect([seen.at(-1), fake.logged]).toEqual([
      expect.objectContaining({
        data: {
          openCount: 3,
          openings: [5, 5, 5],
          closedCount: null,
          unansweredAt: [],
          approver: null,
          notebook: null,
          open: BODY.lists.open,
          closed: [],
        },
      }),
      ["the fields of needs_you couldn't be read"],
    ]);
  });

  it("gives whose rules the approver answers by, and why the person's can't be used", () => {
    const { fake, render } = mount();
    const seen: Async<NeedsYou>[] = [];
    render(createElement(Seen, { seen, closed: 0 }));
    const fields = { ...BODY.fields, approverBy: "user_rules", approverProblem: "it is empty" };
    act(() => fake.view(1, { ...BODY, fields }));
    expect(seen.at(-1)).toMatchObject({
      data: { approver: { isOn: true, by: "user_rules", problem: "it is empty" } },
    });
  });

  it("gives the harness the approver is, as the daemon names it", () => {
    const { fake, render } = mount();
    const seen: Async<NeedsYou>[] = [];
    render(createElement(Seen, { seen, closed: 0 }));
    const fields = { ...BODY.fields, approverBy: "bazhen_rules", approverHarness: "codex" };
    act(() => fake.view(1, { ...BODY, fields }));
    expect(seen.at(-1)).toMatchObject({ data: { approver: { harness: "codex" } } });
  });

  it("gives the file the person's own rules go in, or its name where the daemon doesn't say", () => {
    const { fake, render } = mount();
    const seen: Async<NeedsYou>[] = [];
    render(createElement(Seen, { seen, closed: 0 }));
    const approverFile = "~/.config/bazhen/prompts/approver.md";
    act(() => fake.view(1, { ...BODY, fields: { ...BODY.fields, approverFile } }));
    const said = seen.at(-1);
    act(() => fake.view(1, BODY));
    expect([said, seen.at(-1)]).toMatchObject([
      { data: { approver: { file: approverFile } } },
      { data: { approver: { file: "prompts/approver.md" } } },
    ]);
  });

  it("leaves out a row it can't read, and logs it", () => {
    const { fake, render } = mount();
    const seen: Async<NeedsYou>[] = [];
    render(createElement(Seen, { seen, closed: 0 }));
    const odd = { ...row("x", "From another build"), tone: "shimmer" };
    act(() =>
      fake.view(1, { ...BODY, lists: { open: [odd, row("a", "Allow Bash")], closed: [] } }),
    );
    act(() => fake.changes(1, [{ op: "set", field: "closedCount", value: 5 }]));
    expect([
      openOf(seen.at(-1)).map((need) => need.id),
      fake.logged.includes("a row of needs_you couldn't be read; it's left out"),
    ]).toEqual([["a"], true]);
  });

  it("leaves out an action it doesn't know, and keeps the row with the others", () => {
    const { fake, render } = mount();
    const seen: Async<NeedsYou>[] = [];
    render(createElement(Seen, { seen, closed: 0 }));
    const later = [["snooze", "dismiss"], ["snooze"]].map((actions, at) => ({
      ...row(`${at}`, "From a later build"),
      actions,
    }));
    act(() => fake.view(1, { ...BODY, lists: { open: later, closed: [] } }));
    expect([openOf(seen.at(-1)).map((need) => need.actions), fake.logged]).toEqual([
      [["dismiss"], []],
      [],
    ]);
  });

  it("logs a row it can't read by its id and where it failed, and none of what it holds", () => {
    const { fake, render } = mount();
    render(createElement(Seen, { seen: [], closed: 0 }));
    const odd = {
      ...row("x", "Deploy the secret project"),
      detail: {
        command: "rm -rf ~/private",
        cut: [],
        cwd: null,
        files: null,
        path: null,
        tool: "Bash",
      },
      tone: "shimmer",
    };
    act(() => fake.view(1, { ...BODY, lists: { open: [odd], closed: [] } }));
    const logged = JSON.stringify(fake.details);
    expect([
      fake.details,
      ["secret", "private", "shimmer"].filter((word) => logged.includes(word)),
    ]).toEqual([[{ id: "x", issues: [{ path: ["tone"], code: "invalid_value" }] }], []]);
  });

  it("logs a row it can't read to each app that reads it", () => {
    const odd = { ...row("x", "From another build"), tone: "shimmer" };
    const apps = [mount(), mount()];
    for (const { fake, render } of apps) {
      render(createElement(Seen, { seen: [], closed: 0 }));
      act(() => fake.view(1, { ...BODY, lists: { open: [odd], closed: [] } }));
    }
    expect(apps.map(({ fake }) => fake.logged.length)).toEqual([1, 1]);
  });

  it("renders again only the row a change puts, and the list once", () => {
    const { fake, render } = mount();
    const renders: string[] = [];
    render(createElement(Inbox, { renders }));
    act(() => fake.view(1, BODY));
    renders.length = 0;
    act(() => fake.changes(1, [{ op: "put", list: "open", row: row("b", "Allow Edit, again") }]));
    expect(renders).toEqual(["list", "b"]);
  });
});

describe("useNeedRow", () => {
  it("reads the view the list beside it opened, finding its closed rows", () => {
    const { fake, render } = mount();
    const renders: string[] = [];
    render([
      createElement(Seen, { key: "list", seen: [], closed: 2 }),
      createElement(Need, { key: "z", id: "z", closed: 2, renders }),
    ]);
    act(() =>
      fake.view(1, { ...BODY, lists: { ...BODY.lists, closed: [row("z", "Allowed Grep")] } }),
    );
    expect([fake.sent.filter((s) => s.type === "open").length, renders.at(-1)]).toEqual([
      1,
      "z:Allowed Grep",
    ]);
  });

  it("renders again only when a change touches its own row, open or closed", () => {
    const { fake, render } = mount();
    const renders: string[] = [];
    render([
      createElement(Need, { key: "a", id: "a", closed: 0, renders }),
      createElement(Need, { key: "b", id: "b", closed: 0, renders }),
    ]);
    act(() => fake.view(1, BODY));
    renders.length = 0;
    act(() =>
      fake.changes(1, [
        { op: "set", field: "closedCount", value: 5 },
        { op: "drop", list: "open", id: "a" },
      ]),
    );
    act(() => fake.changes(1, [{ op: "put", list: "closed", row: row("a", "Allowed Bash") }]));
    expect(renders).toEqual(["a:none", "a:Allowed Bash"]);
  });
});

describe("useNeedActions", () => {
  it("posts each action to its route, each under a fresh key", async () => {
    const { fake, render } = mount();
    const held: NeedActions[] = [];
    render(createElement(Actions, { held }));
    const [actions] = held;
    await actions?.answer("att_1", "allow");
    await actions?.reply("att/2", "go on");
    await actions?.resend("att_3");
    await actions?.dismiss("att_4");
    await actions?.dismissNotice("ntc_5");
    await actions?.reopen("ntc_6");
    expect(fake.sent.filter((s) => s.type === "act")).toEqual([
      {
        type: "act",
        path: "/v1/attention/att_1/answer",
        body: { decision: "allow" },
        key: "key-1",
      },
      { type: "act", path: "/v1/attention/att%2F2/reply", body: { body: "go on" }, key: "key-2" },
      { type: "act", path: "/v1/attention/att_3/resend", body: {}, key: "key-3" },
      { type: "act", path: "/v1/attention/att_4/dismiss", body: {}, key: "key-4" },
      { type: "act", path: "/v1/notices/ntc_5/dismiss", body: {}, key: "key-5" },
      { type: "act", path: "/v1/needs/ntc_6/reopen", body: {}, key: "key-6" },
    ]);
  });

  it("sends a key taken for an action on each try of it", async () => {
    const { fake, render } = mount();
    const held: NeedActions[] = [];
    render(createElement(Actions, { held }));
    const [actions] = held;
    const key = actions?.newKey();
    await actions?.answer("att_1", "deny", key);
    await actions?.answer("att_1", "deny", key);
    expect(fake.sent.filter((s) => s.type === "act").map((s) => s.key)).toEqual([key, key]);
  });
});
