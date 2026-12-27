import { describe, expect, it } from "vitest";
import { STORED_AS, type SettingName } from "./device-settings.ts";
import { fakeDevice } from "./device-settings.fixture.ts";

const NAMES: SettingName[] = ["fontFamily", "fontSize", "keyMap", "optionIsMeta"];

describe("a device's settings", () => {
  it.each([
    ["fontFamily", "Iosevka Term"],
    ["fontSize", "16"],
    ["keyMap", '{"shift+enter": null}'],
    ["optionIsMeta", "true"],
  ] as const)("stores %s under its key and wakes who watches", (name, text) => {
    const { store, items } = fakeDevice();
    const seen: unknown[] = [];
    store.watch(() => seen.push(store.current().stored[name].text));
    expect([store.save(name, text), items.get(STORED_AS[name]), seen]).toEqual([
      null,
      text,
      [text],
    ]);
  });

  it("applies what is saved, and the default again once it is forgotten", () => {
    const { store } = fakeDevice();
    const applied = () => {
      const { keys, terminal } = store.current().settings;
      return [terminal.fontFamily, [...keys], terminal.optionIsMeta];
    };
    const defaults = applied();
    store.save("fontFamily", "Iosevka");
    store.save("keyMap", '{"shift+enter": null}');
    store.save("optionIsMeta", "true");
    const saved = applied();
    for (const name of NAMES) store.forget(name);
    expect([defaults, saved, applied()]).toEqual([
      [null, [], false],
      ['"Iosevka"', [["shift+enter", null]], true],
      [null, [], false],
    ]);
  });

  it("refuses a value that can't be used, says why, and keeps the one stored", () => {
    const { store, items } = fakeDevice({ "bazhen.fontFamily": "Iosevka" });
    expect([
      store.save("fontFamily", "a,,b"),
      store.save("keyMap", "x"),
      store.save("optionIsMeta", "yes"),
      [...items],
    ]).toEqual([
      "an empty name between its commas",
      "not JSON: line 1 needs a { to start with",
      '"yes" is not true or false',
      [["bazhen.fontFamily", "Iosevka"]],
    ]);
  });

  it.each([["optionIsMeta", "true or false"]] as const)(
    "cuts a long stored %s short in saying why it can't be used",
    (name, values) => {
      const { store } = fakeDevice({ [STORED_AS[name]]: "x".repeat(500) });
      expect(store.current().stored[name].why).toBe(`"${"x".repeat(39)}…" is not ${values}`);
    },
  );

  it("leaves a stored value it can't use as it is, with why, until it is forgotten", () => {
    const bad = {
      "bazhen.fontFamily": "a,,b",
      "bazhen.optionIsMeta": "yes",
    };
    const { store, items } = fakeDevice(bad);
    const { fontFamily, optionIsMeta } = store.current().stored;
    const opened = Object.fromEntries(items);
    for (const name of NAMES) store.forget(name);
    expect([opened, fontFamily, optionIsMeta, items.size]).toEqual([
      bad,
      { text: "a,,b", why: "an empty name between its commas" },
      { text: "yes", why: '"yes" is not true or false' },
      0,
    ]);
  });

  it("makes curly quotes straight where the text can't be used with them", () => {
    const { store, items } = fakeDevice();
    store.save("fontFamily", "“Iosevka Term”, ‘Menlo’");
    store.save("keyMap", '{"alt+q": "“"}');
    expect([items.get("bazhen.fontFamily"), items.get("bazhen.keyMap")]).toEqual([
      "\"Iosevka Term\", 'Menlo'",
      '{"alt+q": "“"}',
    ]);
  });

  it("keeps the curly quotes it needn't make straight for the text to be used", () => {
    const { store, items } = fakeDevice();
    store.save("keyMap", "{“ctrl+j”: “it’s”}");
    expect(items.get("bazhen.keyMap")).toBe('{"ctrl+j": "it’s"}');
  });

  it.each([
    ["{“ctrl+j”: “x”", "not JSON: line 1 needs a comma or a } before what comes next"],
    ['{"hyper+j": "say “hi”"}', 'unknown chord "hyper+j"'],
  ])("says what is wrong with %s beside its curly quotes", (text, why) => {
    expect(fakeDevice().store.save("keyMap", text)).toBe(why);
  });

  it("applies a change the browser doesn't keep, and says it isn't kept", () => {
    const { store } = fakeDevice({}, { blocked: true });
    const before = store.current().isKept;
    store.save("fontSize", "16");
    const { settings, isKept } = store.current();
    store.forget("fontSize");
    expect([before, settings.terminal.fontSize, isKept, store.current().isKept]).toEqual([
      true,
      16,
      false,
      true,
    ]);
  });

  it.each(["bazhen.fontSize", null])(
    "lets another tab's change (key %s) replace one the browser didn't keep",
    (key) => {
      const { store, items, otherTab } = fakeDevice({}, { blocked: true });
      store.save("fontSize", "16");
      items.set("bazhen.fontSize", "18");
      otherTab(key, "18");
      const { settings, isKept } = store.current();
      expect([settings.terminal.fontSize, isKept]).toEqual([18, true]);
    },
  );

  it("follows another tab's change, and leaves its other settings alone", () => {
    const { store, items, otherTab } = fakeDevice({ "bazhen.fontFamily": "Menlo" });
    let woken = 0;
    store.watch(() => (woken += 1));
    otherTab("bazhen.shells-dock", "{}");
    const ignored = woken;
    otherTab("bazhen.fontFamily", "Iosevka");
    store.save("fontSize", "16");
    expect([
      ignored,
      store.current().settings.terminal.fontFamily,
      items.get("bazhen.fontFamily"),
    ]).toEqual([0, '"Iosevka"', "Iosevka"]);
  });
});
