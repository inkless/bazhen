// Loaded beside the app: logs who has the keyboard at each step, and does the steps.
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { BaseWindow, View, app, webContents } from "electron";

const run = promisify(execFile);
const OUT = process.env.TRIAL_OUT;
const rest = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const t0 = Date.now();
const log = (...what) =>
  console.log(
    `[${String(Date.now() - t0).padStart(6)}]`,
    ...what.map((one) => (typeof one === "string" ? one : JSON.stringify(one))),
  );
const jxa = (script) =>
  run("osascript", ["-l", "JavaScript", "-e", `ObjC.import("CoreGraphics"); ${script}`]).catch(
    (error) => log("osascript failed", String(error)),
  );
/** A real key, by its code on a Mac's keyboard, as a person's press comes. */
const key = (code, flags = 0) =>
  jxa(`for (const down of [true, false]) {
    const e = $.CGEventCreateKeyboardEvent(null, ${code}, down);
    $.CGEventSetFlags(e, ${flags});
    $.CGEventPost(0, e);
    delay(0.05);
  }`);
const CMD = 0x100000;
const SHIFT = 0x20000;
const click = (x, y) =>
  jxa(`for (const type of [5, 1, 2]) {
    $.CGEventPost(0, $.CGEventCreateMouseEvent(null, type, { x: ${x}, y: ${y} }, 0));
    delay(0.05);
  }`);
let shots = 0;
const shot = async (name) => {
  shots += 1;
  const file = `${OUT}/${String(shots).padStart(2, "0")}-${name}.png`;
  await run("screencapture", ["-x", file]).catch((error) => log("no picture", String(error)));
};

let quiet = false;
for (const name of ["addChildView", "removeChildView"]) {
  const as = View.prototype[name];
  View.prototype[name] = function (...given) {
    log(`${this.constructor.name}.${name}`, given[0]?.webContents?.id ?? "?");
    return as.apply(this, given);
  };
}
let isWrapped = false;
app.on("web-contents-created", (_event, made) => {
  log("made", made.id);
  if (!isWrapped) {
    isWrapped = true;
    let proto = made;
    while (proto !== null && !Object.hasOwn(proto, "isFocused"))
      proto = Object.getPrototypeOf(proto);
    for (const name of ["isFocused", "focus"]) {
      const as = proto[name];
      proto[name] = function (...given) {
        const gave = as.apply(this, given);
        if (!quiet) log(`  ${this.id}.${name}() -> ${gave}`);
        return gave;
      };
    }
  }
  for (const what of ["focus", "blur"]) made.on(what, () => log(`  ${made.id} ${what} event`));
  made.on("before-input-event", (_e, { type, key: pressed, meta }) =>
    log(`  ${made.id} hears ${type} ${meta ? "cmd+" : ""}${pressed}`),
  );
});

const tree = (view) => ({
  id: view.webContents?.id,
  at: Object.values(view.getBounds()).join(","),
  seen: view.getVisible(),
  children: view.children.map(tree),
});
const state = async (name) => {
  quiet = true;
  const window = BaseWindow.getAllWindows()[0];
  log(`== ${name}: window focused ${window.isFocused()} visible ${window.isVisible()}`);
  log("   views", tree(window.contentView));
  for (const one of webContents.getAllWebContents()) {
    const says = await one
      .executeJavaScript(
        `({ has: document.hasFocus(), at: document.activeElement?.id || document.activeElement?.tagName, seen: document.visibilityState, asked: window.asked?.slice(-4), typed: document.getElementById("words")?.value, count: document.getElementById("count")?.textContent, size: innerWidth + "x" + innerHeight })`,
      )
      .catch(String);
    log(`   ${one.id} isFocused ${one.isFocused()}`, says);
  }
  quiet = false;
  await shot(name);
};

const page = () => webContents.fromId(1);
const steps = async () => {
  const window = BaseWindow.getAllWindows()[0];
  window.on("focus", () => log("  window focus event"));
  window.on("blur", () => log("  window blur event"));
  app.focus({ steal: true });
  window.focus();
  await rest(1500);
  await state("opened");
  const { x, y } = window.getContentBounds();
  await click(x + 200, y + 150);
  await rest(700);
  await state("clicked");
  await page().executeJavaScript(`window.finds()`);
  await rest(1500);
  await state("asked-by-the-page");
  for (const code of [45, 14, 14, 2, 37, 14]) await key(code);
  await rest(1200);
  await state("typed-needle");
  await key(36);
  await rest(700);
  await state("enter");
  await key(36, SHIFT);
  await rest(700);
  await state("shift-enter");
  await key(53);
  await rest(700);
  await state("escape");
  await click(x + 200, y + 150);
  await rest(500);
  await key(3, CMD);
  await rest(1500);
  await state("cmd-f");
};
app.whenReady().then(async () => {
  await rest(6000);
  await steps().catch((error) => log("FAILED", String(error?.stack)));
  app.exit(0);
});
