import { runInNewContext } from "node:vm";
import { describe, expect, it } from "vitest";
import { type MenuAsk, askShown } from "./menu-asks.ts";

const NOW = 1_000;

/** How the page shown stands; it answers in time, unless `isLate`. */
interface Stands {
  readonly answer?: () => Promise<unknown>;
  readonly notice?: string | null;
  readonly isLate?: boolean;
}

/** All that is done of `what`, and what the page was given to run. */
async function picked(what: MenuAsk, { answer, notice = null, isLate = false }: Stands) {
  const done: string[] = [];
  const scripts: string[] = [];
  await askShown(
    {
      name: "dev box",
      notice: () => notice,
      run(script) {
        scripts.push(script);
        return answer?.() ?? new Promise(() => undefined);
      },
      reload: () => void done.push("reload"),
      again: () => void done.push("again"),
    },
    what,
    {
      say: (why, how) => void done.push(`${why} ${how}`),
      after(_ms, run) {
        if (isLate) run();
      },
      now: () => NOW,
    },
  );
  return { done, scripts };
}
/** What is done of each of the three. */
const all = async (stands: Stands) => {
  const [settings, page, config] = await Promise.all([
    picked("settings", stands),
    picked("page.reload", stands),
    picked("config.reload", stands),
  ]);
  return { settings: settings.done, page: page.done, config: config.done };
};

describe("what the menu asks of the page shown", () => {
  it("leaves all of it to a page that takes it", async () => {
    expect(await all({ answer: async () => false })).toEqual({
      settings: [],
      page: [],
      config: [],
    });
  });

  it("tells the page in an event it can take, and not once the app gave it up", async () => {
    const { scripts } = await picked("config.reload", { answer: async () => false });
    const told: unknown[] = [];
    const run = (now: number): unknown =>
      runInNewContext(String(scripts[0]), {
        Date: { now: () => now },
        CustomEvent,
        dispatchEvent(event: CustomEvent<unknown>) {
          told.push([event.type, event.cancelable, event.detail]);
          return false;
        },
      });
    expect([run(NOW + 3_000), run(NOW + 3_001), told]).toEqual([
      false,
      true,
      [["bazhen-menu", true, "config.reload"]],
    ]);
  });

  it("loads an older page itself, and says of the rest that Bazhen there is older", async () => {
    const older = {
      settings: ["The Bazhen on dev box is older than this app. Open Settings in its page."],
      page: ["reload"],
      config: ["The Bazhen on dev box is older than this app. Press Reload in its Settings."],
    };
    expect(await all({ answer: async () => true })).toEqual(older);
    // Another computer's page may answer anything.
    expect(await all({ answer: async () => "false" })).toEqual(older);
  });

  it("loads a page that doesn't answer in time, or goes, and says of the rest that it doesn't", async () => {
    const stuck = {
      settings: [
        "The page of dev box doesn't answer. If it stays so, quit Bazhen and open it again. Agents and terminals run on.",
      ],
      page: ["reload"],
      config: [
        "The page of dev box doesn't answer. config.toml wasn't reloaded. If it stays so, quit Bazhen and open it again. Agents and terminals run on.",
      ],
    };
    expect(await all({ isLate: true })).toEqual(stuck);
    expect(await all({ answer: () => Promise.reject(new Error("gone")) })).toEqual(stuck);
  });

  it("asks nothing of a notice: it is tried again, or says why nothing was reloaded", async () => {
    const notice = "dev box can't be reached now.";
    expect(await all({ notice })).toEqual({
      settings: [],
      page: ["again"],
      config: ["dev box can't be reached now. config.toml wasn't reloaded."],
    });
    const { scripts } = await picked("page.reload", { notice });
    expect(scripts).toEqual([]);
  });
});
