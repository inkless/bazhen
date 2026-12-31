// Loaded beside the app that shows a real Bazhen: presses real keys, and asks the screen for the bar.
import { execFile, execFileSync } from "node:child_process";
import { promisify } from "node:util";
import { BaseWindow, WebContentsView, app, nativeImage, webContents } from "electron";

const run = promisify(execFile);
const OUT = process.env.TRIAL_OUT;
const AGENT = process.env.TRIAL_AGENT;
const BAR = "Find in this page";
const rest = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const jxa = (script) =>
  run("osascript", ["-l", "JavaScript", "-e", `ObjC.import("CoreGraphics"); ${script}`]);
/** A real key, by its code on a Mac's keyboard, as a person's press comes. */
const key = (code, flags = 0) =>
  jxa(`${flags === CMD ? "const c = $.CGEventCreateKeyboardEvent(null, 55, true); $.CGEventSetFlags(c, " + CMD + "); $.CGEventPost(0, c); delay(0.1);" : ""}
  for (const down of [true, false]) {
    const e = $.CGEventCreateKeyboardEvent(null, ${code}, down);
    $.CGEventSetFlags(e, ${flags});
    $.CGEventPost(0, e);
    delay(0.05);
  }
  ${flags === CMD ? "const d = $.CGEventCreateKeyboardEvent(null, 55, false); $.CGEventSetFlags(d, 0); $.CGEventPost(0, d);" : ""}`);
const CMD = 0x100000;
const SHIFT = 0x20000;
const click = (x, y) =>
  jxa(`for (const type of [5, 1, 2]) {
    $.CGEventPost(0, $.CGEventCreateMouseEvent(null, type, { x: ${x}, y: ${y} }, 0));
    delay(0.05);
  }`);

let failed = 0;
const check = (what, holds, detail = "") => {
  if (!holds) failed += 1;
  console.log(`${holds ? "ok  " : "FAIL"} ${what} ${detail}`);
};
const page = () => webContents.fromId(1);
const bar = () => webContents.getAllWebContents().find((one) => one.getTitle() === BAR);
const barAt = (view = BaseWindow.getAllWindows()[0].contentView, left = 0, top = 0) => {
  const { x, y, width, height } = view.getBounds();
  const at = { x: left + x, y: top + y, width, height };
  if (view instanceof WebContentsView && view.webContents.getTitle() === BAR) return at;
  for (const child of view.children) {
    const found = barAt(child, at.x, at.y);
    if (found !== null) return found;
  }
  return null;
};
let shots = 0;
/** How much of what the bar has drawn is on the screen, 0 to 1, with a picture kept. */
const inSight = async (name) => {
  shots += 1;
  const file = `${OUT}/${String(shots).padStart(2, "0")}-${name}.png`;
  await run("screencapture", ["-x", file]);
  const at = barAt();
  if (at === null) return 0;
  const { x, y } = BaseWindow.getAllWindows()[0].getContentBounds();
  const screen = nativeImage.createFromPath(file);
  const drawn = (await bar().capturePage()).toBitmap();
  const seen = screen.crop({ ...at, x: x + at.x, y: y + at.y }).toBitmap();
  if (seen.length !== drawn.length) return `sizes ${seen.length} ${drawn.length}`;
  const differs = (one, other, from) =>
    [0, 1, 2].some((side) => Math.abs(drawn[one + side] - other[from + side]) > 40);
  const ground = (28 * at.width + 11) * 4;
  let [marks, there] = [0, 0];
  for (let one = 0; one < drawn.length; one += 4) {
    if (drawn[one + 3] !== 255 || !differs(one, drawn, ground)) continue;
    marks += 1;
    if (!differs(one, seen, one)) there += 1;
  }
  return marks === 0 ? 0 : there / marks;
};
const inBar = (script) => bar()?.executeJavaScript(script);
const count = () => inBar(`document.getElementById("count").textContent`);
const inPane = () =>
  page().executeJavaScript(
    `document.hasFocus() && (document.querySelector(".reader .bz-scroll-pane")?.contains(document.activeElement) ?? false)`,
  );

const steps = async () => {
  const window = BaseWindow.getAllWindows()[0];
  app.focus({ steal: true });
  window.focus();
  await rest(1500);
  const { origin } = new URL(page().getURL());
  console.log("page at", origin, "window focused", window.isFocused());
  for (const place of ["/notebook", `/agents/${AGENT}/files`]) {
    for (const file of ["plan.md", "site.html"]) {
      const name = `${place === "/notebook" ? "notebook" : "details"}-${file}`;
      await page().loadURL(`${origin}${place}/${process.env.TRIAL_FOLDER}/${file}`);
      await rest(4000);
      const at = await page().executeJavaScript(
        `(() => { const r = document.querySelector(".reader .bz-scroll-pane").getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + Math.min(200, r.height / 2) }; })()`,
      );
      const { x, y } = window.getContentBounds();
      await click(x + at.x, y + at.y);
      await rest(700);
      check(`${name}: the person is in the file`, await inPane());
      await key(3, CMD);
      await rest(1500);
      const share = await inSight(`${name}-open`);
      check(`${name}: Cmd+F opens the bar in sight`, share > 0.8, String(share));
      check(`${name}: the bar has the keyboard`, bar()?.isFocused() === true);
      for (const code of [45, 14, 14, 2, 37, 14]) await key(code);
      await rest(1500);
      check(`${name}: typing finds`, (await count()) === "1 of 2", await count());
      await key(36);
      await rest(700);
      check(`${name}: Enter goes on`, (await count()) === "2 of 2", await count());
      await key(36, SHIFT);
      await rest(700);
      check(`${name}: Shift+Enter goes back`, (await count()) === "1 of 2", await count());
      await inSight(`${name}-found`);
      await key(53);
      await rest(700);
      check(`${name}: Escape closes it`, barAt() === null);
      check(`${name}: the focus is back in the file`, await inPane());
    }
  }
  // Nobody is in the page while another program is in front: the bar stays away.
  execFileSync("osascript", ["-e", 'tell application "Finder" to activate']);
  await rest(1500);
  check("another program is in front", !window.isFocused());
  await page().executeJavaScript(
    `dispatchEvent(new KeyboardEvent("keydown", { key: "f", code: "KeyF", metaKey: true, bubbles: true, cancelable: true })); 0`,
  );
  await rest(1000);
  check("no bar while the person is elsewhere", barAt() === null);
  check("and the window stays behind", !window.isFocused());
};
app.whenReady().then(async () => {
  await rest(8000);
  await steps().catch((error) => check("the steps ran", false, String(error?.stack)));
  app.exit(failed === 0 ? 0 : 1);
});
