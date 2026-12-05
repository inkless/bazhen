import type { Page } from "@playwright/test";
import { HISTORY_LINES } from "@bazhen/protocol/web";
import { atBottom, expect, onAlternateScreen, screen, status, test, viewportTop } from "./page.ts";
import { workDir } from "./env.ts";

// What a person runs in a shell terminal, end to end: the page, the daemon and a holder, with
// each program as the distribution ships it. Full-screen programs draw on the alternate screen,
// where the wheel goes to a program that asked for mouse reports, and otherwise becomes arrow
// keys, as ordinary terminals do.

const WORK = workDir();
/** A line that ends at a shell's prompt: xterm pads the rest of the row with blanks. */
const PROMPT = /[$#%>][\s\u00a0]*$/m;

/** A standalone shell in the work directory, open in the centre and driven by this page. */
async function shell(page: Page): Promise<string> {
  await page.goto("/");
  const shellId = await page.evaluate(async (cwd) => {
    const res = await fetch("/v1/shells", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ idempotencyKey: crypto.randomUUID(), cwd }),
    });
    return String(Reflect.get(Object(await res.json()), "terminalId"));
  }, WORK);
  opened.push(shellId);
  await page.goto(`/#/shell/${shellId}`);
  const pane = page.getByRole("article", { name: /^shell / });
  await pane.locator(".xterm-screen").click();
  await expect(status(pane)).toHaveText("Driving");
  await expect.poll(() => screen(page, shellId), { timeout: 15_000 }).toMatch(PROMPT);
  return shellId;
}

async function run(page: Page, line: string): Promise<void> {
  await page.keyboard.type(line);
  await page.keyboard.press("Enter");
}

/**
 * The first line the terminal shows, trimmed: what a scroll moves. Read at the top of the view,
 * not the buffer's start: a program's redraws can push earlier lines into the page's scrollback.
 */
const topLine = async (page: Page, shellId: string) => {
  const lines = (await screen(page, shellId)).split("\n");
  return lines[await viewportTop(page, shellId)]?.trim() ?? "";
};

/**
 * Waits until the program the shell ran has ended and the shell has its terminal back, as the
 * daemon sees the foreground: a key typed sooner can still reach the exiting program.
 */
async function idle(page: Page, shellId: string): Promise<void> {
  await expect
    .poll(
      () =>
        page.evaluate(async (id) => {
          const state: unknown = await (await fetch("/v1/state")).json();
          const listed: unknown = Reflect.get(Object(state), "shells");
          const found: unknown = Array.isArray(listed)
            ? listed.find((s: unknown) => Reflect.get(Object(s), "id") === id)
            : undefined;
          return Reflect.get(Object(found), "foreground") === null;
        }, shellId),
      { timeout: 15_000 },
    )
    .toBe(true);
  await expect.poll(() => screen(page, shellId)).toMatch(PROMPT);
}

/**
 * Waits until the page knows the program is on its alternate screen, from the bytes it has
 * parsed: the wheel becomes arrow keys there, and before that it scrolls the page's scrollback.
 */
async function alternate(page: Page, shellId: string): Promise<void> {
  await expect.poll(() => onAlternateScreen(page, shellId), { timeout: 15_000 }).toBe(true);
}

/** The lines the terminal shows now, top to bottom, without the page's scrollback above them. */
async function visible(page: Page, shellId: string): Promise<string[]> {
  const lines = (await screen(page, shellId)).split("\n");
  return lines.slice(await viewportTop(page, shellId));
}

/** The number the program shows on its top line, as `seq`'s output scrolls: NaN for anything else. */
const topNumber = async (page: Page, shellId: string) => Number(await topLine(page, shellId));

/**
 * Turns the wheel down and checks the program scrolled, not the page: its top line is a later
 * line of its text, and the view is still the terminal's live screen, not the page's scrollback.
 * The view's own position moves either way: a program's scroll can arrive as lines pushed off
 * the top, which the page keeps as scrollback, so only being at the bottom tells the two apart.
 */
async function programScrolls(page: Page, shellId: string): Promise<void> {
  await wheelDown(page);
  await expect.poll(() => topNumber(page, shellId)).toBeGreaterThan(1);
  expect(await atBottom(page, shellId)).toBe(true);
}

/**
 * The terminal's screen as its holder has it, after up to `history` rows of its history, as the
 * daemon reads it: each row ends in a newline, and `history` says how many rows are history.
 */
async function holderScreen(page: Page, terminalId: string, history: number) {
  return page.evaluate(
    async ([terminal, rows]) => {
      const response = await fetch(`/v1/terminals/${terminal}/screen?history=${rows}`);
      if (!response.ok) throw new Error(`screen of ${terminal}: ${response.status}`);
      const body: unknown = await response.json();
      return {
        text: String(Reflect.get(Object(body), "text")),
        history: Number(Reflect.get(Object(body), "history")),
      };
    },
    [terminalId, history] as const,
  );
}

/** How many rows tall the holder has the shell's terminal: the size its program draws for. */
async function terminalRows(page: Page, shellId: string): Promise<number> {
  const { text, history } = await holderScreen(page, shellId, 0);
  return text.split("\n").length - 1 - history;
}

/**
 * Waits for the page to show other than `rows` rows, for the holder to have the terminal that many
 * rows tall, and for the program to have drawn its last line on the new last row. A screen left as
 * it was can keep its old last line at the bottom; it can't make the terminal the page's new size.
 */
async function redrawsAtNewSize(page: Page, shellId: string, rows: number, last: RegExp) {
  await expect
    .poll(async () => {
      const shown = await visible(page, shellId);
      return [
        shown.length !== rows,
        (await terminalRows(page, shellId)) === shown.length,
        last.test(shown.at(-1) ?? ""),
      ];
    })
    .toEqual([true, true, true]);
}

/** The numbers on lines that hold only a number, top to bottom: what `seq` printed. */
const numbersIn = (text: string) =>
  text.split("\n").flatMap((line) => (/^\d+$/.test(line.trim()) ? [Number(line.trim())] : []));

/** What the holder holds of the shell's terminal, its whole history and its screen, as text. */
async function held(page: Page, shellId: string): Promise<string> {
  return (await holderScreen(page, shellId, HISTORY_LINES)).text;
}

/** The wheel, turned down over the terminal, as a person scrolls. */
async function wheelDown(page: Page): Promise<void> {
  const box = await page.locator(".xterm-screen").boundingBox();
  if (box === null) throw new Error("no terminal on the page");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, 400);
}

/** The shells this file opened, closed after each test so the run's other suites see their own. */
const opened: string[] = [];

test.afterEach(async ({ page }) => {
  await page.evaluate(async (ids) => {
    const state: unknown = await (await fetch("/v1/state")).json();
    const listed: unknown = Reflect.get(Object(state), "shells");
    for (const found of Array.isArray(listed) ? listed : []) {
      const id = String(Reflect.get(Object(found), "id"));
      if (!ids.includes(id)) continue;
      await fetch(`/v1/shells/${id}/close`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          idempotencyKey: crypto.randomUUID(),
          generation: Reflect.get(Object(found), "generation"),
          confirmBusy: true,
        }),
      });
    }
  }, opened.splice(0));
});

test("shows a reopened shell every line of history its holder holds, after a burst of output", async ({
  page,
}) => {
  const id = await shell(page);
  await run(page, `seq 1 ${HISTORY_LINES + 2000}`);
  await idle(page, id);
  const holderHolds = numbersIn(await held(page, id));
  await page.reload();
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toMatch(PROMPT);
  // Every line of the holder's full history, not only some: the page keeps all it is sent.
  expect([holderHolds.length > HISTORY_LINES, holderHolds.at(-1)]).toEqual([
    true,
    HISTORY_LINES + 2000,
  ]);
  expect(numbersIn(await screen(page, id))).toEqual(holderHolds);
});

test("nvim with the mouse on gets the wheel, and takes Esc at once", async ({ page }) => {
  const id = await shell(page);
  await run(page, "seq 1 200 > lines.txt && nvim -u NONE -i NONE -c 'set mouse=a' lines.txt");
  await expect.poll(() => topLine(page, id), { timeout: 15_000 }).toBe("1");
  await alternate(page, id);
  await programScrolls(page, id);

  // Esc with no wait for a sequence it might start: the next keys are commands at once.
  await page.keyboard.type("Goadded");
  await page.keyboard.press("Escape");
  await run(page, ":wq");
  await idle(page, id);
  await run(page, "tail -n 1 lines.txt");
  await expect.poll(() => screen(page, id)).toMatch(/^added$/m);
});

test("less and man scroll with the wheel, as arrow keys", async ({ page }) => {
  const id = await shell(page);
  await run(page, "seq 1 200 > lines.txt && less lines.txt");
  await expect.poll(() => topLine(page, id), { timeout: 15_000 }).toBe("1");
  await alternate(page, id);
  await programScrolls(page, id);
  await page.keyboard.press("q");
  await idle(page, id);

  // No-fill, so each of the 200 lines is a line of the page, as many screens long.
  const page1 = String.raw`.TH PAGE 1\n.SH NAME\npage \\- a page to scroll\n.SH LINES\n.nf\n`;
  await run(page, `printf '${page1}' > page.1 && seq 1 200 >> page.1`);
  await run(page, "MANPAGER=less man ./page.1");
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toContain("a page to scroll");
  await alternate(page, id);
  await expect.poll(() => topLine(page, id)).toContain("PAGE(1)");
  await programScrolls(page, id);
  await page.keyboard.press("q");
});

test("htop and nvim redraw at a new size, and give the shell its screen back on exit", async ({
  page,
}) => {
  const id = await shell(page);
  await run(page, "echo before-htop");
  await run(page, "htop");
  await expect
    .poll(async () => (await visible(page, id)).join("\n"), { timeout: 15_000 })
    .toMatch(/Load average/);
  expect((await visible(page, id)).join("\n")).not.toContain("before-htop");
  const htopRows = (await visible(page, id)).length;
  await page.setViewportSize({ width: 900, height: 500 });
  // htop's key bar is on its last row; at a narrow size its end is cut, never its start.
  await redrawsAtNewSize(page, id, htopRows, /^F1\s*Help/);
  await page.keyboard.press("q");
  await expect.poll(async () => (await visible(page, id)).join("\n")).toContain("before-htop");
  await idle(page, id);

  // With no status line, nvim's ruler is on its last row.
  await run(page, "echo before-nvim && nvim -u NONE -i NONE -c 'set laststatus=0 ruler'");
  await expect.poll(async () => (await visible(page, id)).join("\n")).not.toContain("before-nvim");
  const nvimRows = (await visible(page, id)).length;
  await page.setViewportSize({ width: 1280, height: 800 });
  await redrawsAtNewSize(page, id, nvimRows, /\bAll\s*$/);
  await run(page, ":q");
  await expect.poll(async () => (await visible(page, id)).join("\n")).toContain("before-nvim");
});
