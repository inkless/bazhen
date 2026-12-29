/**
 * What the menu asks of the page shown, each by the name of the web app's own action, as
 * `apps/web/src/shell/keys/menu.ts` takes them.
 */
export type MenuAsk = "settings" | "page.reload" | "config.reload";

/** What the page hears it by. An older one doesn't know it, and leaves it. */
const EVENT = "bazhen-menu";
/** How long a page may take to answer before it counts as stuck. */
export const ANSWERS_MS = 3_000;

/** The page of the computer shown, or the notice in its place. */
export interface ShownPage {
  /** What the computer is called here. */
  readonly name: string;
  /** What the notice in the page's place says; null while Bazhen's page is there. */
  notice(): string | null;
  /** Runs `script` in the page. */
  run(script: string): Promise<unknown>;
  /** Loads the page anew, whatever is in it. */
  reload(): void;
  /** Tries again what the notice says didn't work. */
  again(): void;
}

export interface MenuWorld {
  /** Says in a box why what was asked for isn't done, and `how` it stands or what to do. */
  say(why: string, how: string): void;
  after(ms: number, run: () => void): void;
  /** The time, as the page's own `Date.now` has it. */
  now(): number;
}

/** What the page made of it. */
type Answer = "taken" | "left" | "none";

const answerOf = (page: ShownPage, what: MenuAsk, world: MenuWorld) =>
  new Promise<Answer>((resolve) => {
    const event = `new CustomEvent("${EVENT}", { cancelable: true, detail: "${what}" })`;
    // One that comes to it late leaves it: the person was told by then that it isn't done.
    const script = `Date.now() > ${world.now() + ANSWERS_MS} || dispatchEvent(${event})`;
    page.run(script).then(
      // Another computer's page may answer anything, which is only ever compared.
      (isLeft) => resolve(isLeft === false ? "taken" : "left"),
      () => resolve("none"),
    );
    world.after(ANSWERS_MS, () => resolve("none"));
  });

const NOT_RELOADED = "config.toml wasn't reloaded.";

/** Has `page` do `what`, as the person picked it in the menu, or says why it isn't done. */
export async function askShown(page: ShownPage, what: MenuAsk, world: MenuWorld): Promise<void> {
  const notice = page.notice();
  if (notice !== null) {
    if (what === "page.reload") page.again();
    // For Settings the notice itself says why they aren't there.
    if (what === "config.reload") world.say(notice, NOT_RELOADED);
    return;
  }
  const answer = await answerOf(page, what, world);
  if (answer === "taken") return;
  if (what === "page.reload") {
    // A notice that came meanwhile is to stay.
    if (page.notice() === null) page.reload();
    return;
  }
  if (answer === "left") {
    world.say(
      `The Bazhen on ${page.name} is older than this app.`,
      what === "settings" ? "Open Settings in its page." : "Press Reload in its Settings.",
    );
    return;
  }
  // Not Reload Page, which doesn't end a loop in the page.
  const help = "If it stays so, quit Bazhen and open it again. Agents and terminals run on.";
  world.say(
    `The page of ${page.name} doesn't answer.`,
    what === "settings" ? help : `${NOT_RELOADED} ${help}`,
  );
}
