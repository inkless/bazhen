// @vitest-environment happy-dom
import type { DesktopBridge } from "../../host/desktop-bridge.ts";
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DeviceContext } from "../../shell/device-settings.ts";
import { fakeDevice } from "../../shell/device-settings.fixture.ts";
import { desktopComputers, fakeBridge } from "../../host/app-computers.fixture.ts";
import { appComputers } from "../../host/app-computers.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { computerRow, computersBody } from "../../subjects/computers.fixture.ts";
import { configBody } from "../../subjects/config.fixture.ts";
import { devicesAnswer } from "../../subjects/devices.fixture.ts";
import { LEAD, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { skillsAnswer } from "../../subjects/skills.fixture.ts";
import { WEEK, spent, spentIn } from "../../subjects/spending.fixture.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { serveSettings } from "./settings.fixture.ts";
import { SettingsScreen } from "./SettingsScreen.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const NONE_KEPT = { kept: [] };
const WEEK_READ = "/v1/spending?days=7&limit=1";

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

/** Lets what is read come. */
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/**
 * The screen over a device holding `stored`, its daemon answering every action with `answer`, once all
 * it shows is read, or as far as it gets where `views` leaves one out or `reads` answers otherwise.
 */
async function open(
  stored?: Record<string, string>,
  {
    answer = NONE_KEPT,
    size = "large",
    at,
    views = {},
    reads = {},
    bridge,
    ...how
  }: {
    answer?: unknown;
    blocked?: boolean;
    size?: SizeClass;
    at?: "plugins";
    views?: Parameters<typeof serveSettings>[0];
    reads?: Readonly<Record<string, () => unknown>>;
    /** What the desktop app gives its own computer's page. */
    bridge?: DesktopBridge;
  } = {},
) {
  const device = fakeDevice(stored, how);
  const answers: Readonly<Record<string, () => unknown>> = {
    "/v1/devices": () => devicesAnswer([], null),
    "/v1/presets": () => presetsAnswer([LEAD]),
    "/v1/skills": () => skillsAnswer(),
    [WEEK_READ]: () => WEEK,
    ...reads,
  };
  const { Provide, sent, view, down } = fakeSubjects(
    (path) => (answers[path] ?? (() => answer))(),
    serveSettings(views),
    true,
    null,
  );
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const screen = createElement(
    DeviceContext,
    { value: device.store },
    createElement(SettingsScreen, { at, size }),
  );
  const page = createElement(Provide, null, createElement(ProjectsProvider, null, screen));
  const computers = bridge === undefined ? null : appComputers(bridge);
  const host = { ...fakeHost().host, computers };
  act(() => root.render(createElement(HostContext, { value: host }, page)));
  await settle();
  /** Serves the view `name` with `fields` and nothing in its lists. */
  const serve = (name: string, fields: ViewBody["fields"]) => {
    const sub = sent.filter((s) => s.type === "open").find((s) => s.view === name)?.sub;
    act(() => view(Number(sub), { fields, lists: {} }));
  };
  return { ...device, sent, serve, down: () => act(down) };
}

const group = (label: string) => document.querySelector(`[role=radiogroup][aria-label="${label}"]`);
const radios = (label: string) => [...(group(label)?.querySelectorAll("label") ?? [])];
/** The choices of `label` drawn as picked. */
const picked = (label: string) =>
  radios(label)
    .filter((radio) => radio.querySelector("input")?.checked)
    .map((radio) => radio.textContent);
const pick = (label: string, choice: string) =>
  act(() =>
    radios(label)
      .find((radio) => radio.textContent === choice)
      ?.querySelector("input")
      ?.click(),
  );

const font = () => {
  const input = document.querySelector<HTMLInputElement>("form input");
  if (input === null) throw new Error("no font field");
  return input;
};
/** The terminal keys' field, and its form's button `name`. */
const keys = () => {
  const area = document.querySelector("textarea");
  if (area === null) throw new Error("no field for keys");
  const button = (name: string) =>
    [...(area.form?.querySelectorAll("button") ?? [])].find((b) => b.textContent === name);
  return { area, press: (name: string) => act(() => button(name)?.click()) };
};
/** What the terminal keys' setting says of a keys.toml. */
const keysFileSaid = () =>
  [...document.querySelectorAll("form p")]
    .map((p) => p.textContent)
    .filter((text) => text.startsWith("keys.toml"));
const typeKeys = (text: string) =>
  act(() => {
    Reflect.set(HTMLTextAreaElement.prototype, "value", text, keys().area);
    keys().area.dispatchEvent(new Event("input", { bubbles: true }));
  });

const type = (text: string) =>
  act(() => {
    // Through the prototype, past React's own tracking of the value, as typing sets it.
    Reflect.set(HTMLInputElement.prototype, "value", text, font());
    font().dispatchEvent(new Event("input", { bubbles: true }));
  });
const save = () =>
  act(() => {
    document
      .querySelector("form")
      ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  });
const press = (name: string) =>
  act(() => [...document.querySelectorAll("button")].find((b) => b.textContent === name)?.click());
const problems = () =>
  [...document.querySelectorAll(".settings-problem")].map((p) => p.textContent);

const nameOf = (button: Element) => button.getAttribute("aria-label") ?? button.textContent;
/** The text size as the screen has it: its words, and each of its buttons that can be pressed. */
const textSize = () => {
  const section = document.querySelector('[role=group][aria-label="Terminal text size"]');
  const buttons = [...(section?.querySelectorAll("button") ?? [])];
  const find = (name: string) => buttons.find((button) => nameOf(button) === name);
  return {
    words: section?.querySelector("[role=status]")?.textContent,
    enabled: buttons.filter((button) => !button.disabled).map(nameOf),
    press: (name: string) =>
      act(() => {
        find(name)?.focus();
        find(name)?.click();
      }),
  };
};
const focused = () => document.activeElement?.getAttribute("aria-label");

/** What the font field says it did. */
const done = () => document.querySelector("form [role=status]")?.textContent;

const SMALLER = "Smaller terminal text";
const LARGER = "Larger terminal text";
const DEFAULT = "Use the default size";

/** The headings of the parts drawn. */
const parts = () => [...document.querySelectorAll("h2")].map((heading) => heading.textContent);
const never = () => new Promise(() => undefined);

/** The words of the Spending part and where it leads, its read answered with `read`. */
const spendingSaid = async (read: () => unknown) => {
  await open({}, { reads: { [WEEK_READ]: read } });
  const part = document.querySelector('[aria-labelledby="spending-heading"]');
  const words = [".preset-list-title", ".preset-list-description", ".settings-problem"].map(
    (one) => part?.querySelector(`.preset-list-words:not([aria-hidden]) ${one}`)?.textContent,
  );
  const way = part?.querySelector("a")?.getAttribute("href");
  for (const root of roots.splice(0)) act(() => root.unmount());
  return [...words, way];
};

describe("the settings screen", () => {
  const ALL = [
    "Theme",
    "Projects",
    "What agents are told",
    "Skills",
    "Spending",
    "Plugins",
    "Approver",
    "Computers",
    "Devices",
    "Updates",
    "config.toml",
    "Terminal font",
    "Terminal text size",
    "Terminal keys",
  ];
  const UNREAD = [
    "config",
    "work.projects",
    "plugins",
    "needs_you",
    "computers",
    "keys",
    "updates",
  ];

  it("draws none of its parts until each is read, so that none pushes down another", async () => {
    const seen: unknown[] = [];
    for (const view of UNREAD) {
      await open({}, { views: { [view]: undefined } });
      seen.push(parts());
      for (const root of roots.splice(0)) act(() => root.unmount());
    }
    for (const path of ["/v1/devices", "/v1/presets", "/v1/skills"]) {
      await open({}, { reads: { [path]: never } });
      seen.push(parts());
      for (const root of roots.splice(0)) act(() => root.unmount());
    }
    // One that can't be read holds up nothing.
    const problem = { code: "x", message: "It broke." };
    const fails = () => Promise.reject(Object.assign(new Error("no"), { problem }));
    await open({}, { reads: { "/v1/presets": fails } });
    expect([seen, parts(), problems()]).toEqual([
      seen.map(() => []),
      ALL,
      ["Couldn't read the presets: It broke."],
    ]);
  });

  it("says before all its parts that config.toml has a mistake, as what it leads to is far down", async () => {
    const mistake = configBody([{ line: 12, setting: "memory.remind_at" }]);
    await open({}, { views: { config: mistake } });
    expect(document.querySelector(".settings-body > :first-child")?.textContent).toBe(
      "config.toml has a mistake, so its last change isn't in effect. Show",
    );
  });

  it("opens at the plugins where it is asked to, once they are drawn, and else at its top", async () => {
    const scrolled = vi.spyOn(HTMLElement.prototype, "scrollIntoView");
    await open({});
    const [before, top] = [scrolled.mock.calls.length, document.activeElement?.textContent];
    await open({}, { at: "plugins" });
    const [section] = scrolled.mock.contexts;
    expect([before, top === "Plugins", document.activeElement?.textContent]).toEqual([
      0,
      false,
      "Plugins",
    ]);
    expect(section).toBe(document.activeElement?.closest("section"));
  });

  it("is drawn with what it has after two seconds, or at once when Bazhen can't be reached", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
    const without = ALL.filter((part) => part !== "What agents are told");
    await open({}, { reads: { "/v1/presets": never } });
    await act(() => vi.advanceTimersByTimeAsync(1_500));
    const waiting = parts();
    await act(() => vi.advanceTimersByTimeAsync(500));
    const late = parts();
    for (const root of roots.splice(0)) act(() => root.unmount());
    const { down } = await open({}, { reads: { "/v1/presets": never } });
    down();
    expect([waiting, late, parts()]).toEqual([[], without, without]);
  });

  it("has one part for the computers, once the app told", async () => {
    const { bridge } = fakeBridge(desktopComputers());
    const views = { computers: computersBody([computerRow()]) };
    await open({}, { views, bridge: { ...bridge, listen: () => undefined } });
    const untold = parts();
    for (const root of roots.splice(0)) act(() => root.unmount());
    await open({}, { views, bridge });
    const all = parts();
    expect([untold, all.slice(all.indexOf("Computers"), all.indexOf("Devices"))]).toEqual([
      [],
      ["Computers"],
    ]);
  });

  it("says what agents spent in 7 days, and leads to the page that says on what", async () => {
    const tokens = { ...WEEK, total: spent(0, 1_100_000) };
    const untold = [spentIn("larkspur", 1, spent(0), { unknown: 1 })];
    const unknown = { ...WEEK, total: spent(0), projects: untold };
    expect([
      await spendingSaid(() => WEEK),
      await spendingSaid(() => tokens),
      await spendingSaid(() => unknown),
      await spendingSaid(() => Promise.reject(new Error("no answer"))),
    ]).toEqual([
      ["About $428 in 7 days", "Claude Code’s own estimate, not your bill", undefined, "/spending"],
      ["1.1M tokens in 7 days", "Codex gives tokens, no dollars.", undefined, "/spending"],
      ["Not known in 7 days", "1 agent doesn’t say what it spends.", undefined, "/spending"],
      [undefined, undefined, "Couldn't read what agents spent: no answer", "/spending"],
    ]);
  });

  it("doesn't wait for what agents spent, whose part is there with its way on from the start", async () => {
    await open({}, { reads: { [WEEK_READ]: never } });
    const part = document.querySelector('[aria-labelledby="spending-heading"]');
    expect([
      parts(),
      part?.querySelector(".preset-list-words")?.textContent,
      part?.querySelector("a")?.getAttribute("href"),
    ]).toEqual([ALL, "Adding up the last 7 days…", "/spending"]);
  });

  it("has a way back beside its heading at every size but compact, whose tabs lead elsewhere", async () => {
    const sizes = ["large", "expanded", "medium", "compact"] as const;
    const ways: unknown[] = [];
    for (const size of sizes) {
      await open({}, { size });
      ways.push([...document.querySelectorAll("header a")].map((link) => link.textContent));
      for (const root of roots.splice(0)) act(() => root.unmount());
    }
    expect(ways).toEqual([["Back"], ["Back"], ["Back"], []]);
  });

  it("shows the daemon's theme, and asks for another as it is picked", async () => {
    const { sent } = await open();
    const before = picked("Theme");
    await act(async () => pick("Theme", "Dark"));
    const asked = { type: "act", path: "/v1/theme", body: { theme: "dark" } };
    expect([before, picked("Theme"), sent.filter((s) => s.type === "act"), problems()]).toEqual([
      ["System"],
      ["Dark"],
      [expect.objectContaining(asked)],
      [],
    ]);
  });

  it("shows whose colors the page is drawn in, and asks for others as they are picked", async () => {
    const { sent } = await open();
    const before = picked("Colors");
    await act(async () => pick("Colors", "AaAaGruvbox"));
    const asked = { type: "act", path: "/v1/theme/colours", body: { colours: "gruvbox" } };
    expect([before, picked("Colors"), sent.filter((s) => s.type === "act"), problems()]).toEqual([
      ["AaAaBazhen"],
      ["AaAaGruvbox"],
      [expect.objectContaining(asked)],
      [],
    ]);
  });

  it.each([
    [1, "1 terminal kept its old colors."],
    [2, "2 terminals kept their old colors."],
  ])(
    "says how many terminals kept their old colors, for %i, and tries again",
    async (count, said) => {
      const answer = { kept: Array.from({ length: count }, (_, n) => wireId("term", n + 1)) };
      const { sent } = await open({}, { answer });
      await act(async () => pick("Theme", "Light"));
      const seen = problems();
      await act(async () => press("Try again"));
      const light = expect.objectContaining({ path: "/v1/theme", body: { theme: "light" } });
      expect([seen, sent.filter((s) => s.type === "act")]).toEqual([[said], [light, light]]);
    },
  );

  it("offers to try again only where a terminal that kept its old colors could take them", async () => {
    const [older, other] = [wireId("term", 1), wireId("term", 2)];
    const seenWith = async (kept: readonly string[]) => {
      document.body.replaceChildren();
      await open({}, { answer: { kept, older: [older] } });
      await act(async () => pick("Colors", "AaAaGruvbox"));
      const buttons = [...document.querySelectorAll("button")].map((each) => each.textContent);
      return [...problems(), buttons.includes("Try again")];
    };
    expect([await seenWith([older]), await seenWith([older, other])]).toEqual([
      ["1 terminal kept its old colors. Only a new agent or shell takes new ones.", false],
      ["2 terminals kept their old colors.", true],
    ]);
  });

  it("goes back to the theme there was, and says why, when a pick isn't done", async () => {
    const shut = Object.assign(new Error("shut"), {
      problem: { code: "unavailable", message: "The store is shut." },
    });
    await open({}, { reads: { "/v1/theme": () => Promise.reject(shut) } });
    await act(async () => pick("Theme", "Dark"));
    expect([picked("Theme"), problems()]).toEqual([
      ["System"],
      ["The theme wasn't changed. The store is shut."],
    ]);
  });

  it("offers the Option key only on Apple's platforms", async () => {
    const agent = vi.spyOn(navigator, "userAgent", "get").mockReturnValue("X11; Linux x86_64");
    await open();
    const elsewhere = group("Option key");
    agent.mockReturnValue("Macintosh; Intel Mac OS X 10_15_7");
    const { items } = await open();
    pick("Option key", "Sends Alt");
    expect([elsewhere, items.get("bazhen.optionIsMeta")]).toEqual([null, "true"]);
  });

  it("makes the terminal's text a pixel smaller or larger at each press, and goes back to the default", async () => {
    const { items } = await open();
    const steps = [[textSize().words, items.get("bazhen.fontSize")]];
    for (const name of [SMALLER, SMALLER, LARGER, LARGER, LARGER, DEFAULT]) {
      textSize().press(name);
      steps.push([textSize().words, items.get("bazhen.fontSize")]);
    }
    expect(steps).toEqual([
      ["14 px, the default on this device", undefined],
      ["13 px", "13"],
      ["12 px", "12"],
      ["13 px", "13"],
      ["14 px, the default on this device", undefined],
      ["15 px", "15"],
      ["14 px, the default on this device", undefined],
    ]);
  });

  it("offers the default size only once another is chosen, and no size past either end", async () => {
    const offered: unknown[] = [];
    for (const stored of ["10", "14", "20"]) {
      await open({ "bazhen.fontSize": stored });
      offered.push(textSize().enabled);
      document.body.replaceChildren();
    }
    expect(offered).toEqual([
      [LARGER, DEFAULT],
      [SMALLER, LARGER],
      [SMALLER, DEFAULT],
    ]);
  });

  it("moves focus to a button that is left when the one pressed can't be again", async () => {
    await open({ "bazhen.fontSize": "19" });
    textSize().press(LARGER);
    const atTheLargest = focused();
    textSize().press(DEFAULT);
    const atTheDefault = focused();
    for (let size = 14; size > 10; size -= 1) textSize().press(SMALLER);
    const atTheSmallest = focused();
    textSize().press(DEFAULT);
    expect([atTheLargest, atTheDefault, atTheSmallest, focused()]).toEqual([
      SMALLER,
      SMALLER,
      LARGER,
      LARGER,
    ]);
  });

  it("says why a stored text size can't be used, and replaces it with one chosen", async () => {
    const { items } = await open({ "bazhen.fontSize": "99" });
    const opened = [textSize().words, problems()];
    textSize().press(LARGER);
    expect([opened, items.get("bazhen.fontSize"), problems()]).toEqual([
      [
        "14 px, the default on this device",
        [
          'What is stored can\'t be used, so the default applies: "99" is not a whole number from 10 to 20. Change the size or use the default to replace it.',
        ],
      ],
      "15",
      [],
    ]);
  });

  it("saves the font only once asked to, and goes back to the default", async () => {
    const { items } = await open();
    type("Iosevka Term");
    const typed = items.size;
    save();
    const saved = items.get("bazhen.fontFamily");
    press("Use the default");
    expect([typed, saved, items.size, font().value]).toEqual([0, "Iosevka Term", 0, ""]);
  });

  it("takes a font saved empty for the default", async () => {
    const { items } = await open({ "bazhen.fontFamily": "Menlo" });
    type(" ");
    save();
    expect([items.size, problems()]).toEqual([0, []]);
  });

  it("stores nothing of a font it refuses, says why, and keeps what was typed", async () => {
    const { items } = await open({ "bazhen.fontFamily": "Menlo" });
    type("a,,b");
    save();
    expect([
      items.get("bazhen.fontFamily"),
      problems(),
      font().value,
      font().getAttribute("aria-invalid"),
    ]).toEqual(["Menlo", ["Not saved: an empty name between its commas."], "a,,b", "true"]);
  });

  it("shows stored values it can't use and why, and leaves them until they are replaced", async () => {
    const bad = { "bazhen.fontSize": "huge", "bazhen.fontFamily": "a,,b" };
    const { items } = await open(bad);
    const opened = [Object.fromEntries(items), font().value, problems()];
    press(DEFAULT);
    press("Use the default");
    expect([opened, items.size, problems()]).toEqual([
      [
        bad,
        "a,,b",
        [
          "What is stored can't be used, so the default applies: an empty name between its commas.",
          'What is stored can\'t be used, so the default applies: "huge" is not a whole number from 10 to 20. Change the size or use the default to replace it.',
        ],
      ],
      0,
      [],
    ]);
  });

  it("saves the terminal keys as typed, lines and all, and forgets them for the default", async () => {
    const { items, store } = await open();
    const text = '{\n  "ctrl+j": "x"\n}';
    typeKeys(text);
    const typed = items.size;
    keys().press("Save");
    const saved = [items.get("bazhen.keyMap"), [...store.current().settings.keys]];
    keys().press("Use the default");
    expect([typed, saved, items.size, keys().area.value]).toEqual([
      0,
      [text, [["ctrl+j", "x"]]],
      0,
      "",
    ]);
  });

  it("says an old keys.toml isn't read while it is there, and where its tables go", async () => {
    const { serve } = await open();
    const loading = keysFileSaid();
    serve("keys", { problemCount: 0, keysFileLeft: false });
    const gone = keysFileSaid();
    serve("keys", { problemCount: 0, keysFileLeft: true });
    expect([loading, gone, keysFileSaid()]).toEqual([
      [],
      [],
      [
        "keys.toml isn't read any more. Move its tables to [keys] in config.toml, for example " +
          "[terminal] to [keys.terminal].",
      ],
    ]);
  });

  it("names the line or the key of terminal keys it refuses, and not what one sends", async () => {
    const { items } = await open();
    typeKeys('{\n  "ctrl+j": "secret"\n  "ctrl+k": "x"\n}');
    keys().press("Save");
    const broken = problems();
    typeKeys('{"hyper+j": "secret"}');
    keys().press("Save");
    expect([broken, problems(), document.activeElement === keys().area, items.size]).toEqual([
      ["Not saved: not JSON: line 3 needs a comma or a } before what comes next."],
      ['Not saved: unknown chord "hyper+j".'],
      true,
      0,
    ]);
  });

  it("follows another tab, but for a font being typed", async () => {
    const { otherTab } = await open();
    act(() => otherTab("bazhen.fontFamily", "Menlo"));
    const followed = font().value;
    type("Iosevka");
    act(() => otherTab("bazhen.fontFamily", "Monaco"));
    expect([followed, font().value]).toEqual(["Menlo", "Iosevka"]);
  });

  it("keeps a refused font beside its reason when another tab stores a good one", async () => {
    const { otherTab } = await open({ "bazhen.fontFamily": "a,,b" });
    save();
    const refused = [font().value, problems()];
    act(() => otherTab("bazhen.fontFamily", "Menlo"));
    const kept = font().value;
    press("Use the default");
    expect([refused, kept, problems()]).toEqual([
      ["a,,b", ["Not saved: an empty name between its commas."]],
      "a,,b",
      [],
    ]);
  });

  it("says beside the font that it lasts only until the page closes", async () => {
    await open({}, { blocked: true });
    type("Menlo");
    save();
    expect(done()).toBe("Applied, but only until this page closes.");
  });

  it("says its default lasts, though the browser keeps no other change", async () => {
    await open({}, { blocked: true });
    pick("Page theme", "Dark");
    press("Use the default");
    expect(done()).toBe("Using the default.");
  });

  it("says beside the font that it was applied, or its default was", async () => {
    await open();
    type("Menlo");
    save();
    const saved = done();
    press("Use the default");
    expect([saved, done()]).toEqual(["Applied.", "Using the default."]);
  });

  it("says when the browser keeps none of it, though it applies", async () => {
    await open({}, { blocked: true });
    const before = problems();
    textSize().press(LARGER);
    expect([before, textSize().words, problems()]).toEqual([
      [],
      "15 px",
      [expect.stringContaining("This browser isn't keeping your changes")],
    ]);
  });
});
