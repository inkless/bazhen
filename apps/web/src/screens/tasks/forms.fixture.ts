import { act } from "react";
import { wireId } from "../../subjects/subjects.fixture.ts";

/** What the daemon answers a task's action that it takes, and a read of a folder with no files. */
export function taken(path: string) {
  if (path.endsWith("/files")) return { files: [], more: false };
  const assignmentId = path.endsWith("/reopen") ? wireId("asgn", 9) : null;
  return { eventIds: [], assignmentId, preset: "worker" };
}

type Refusal = readonly [code: string | null, message: string];

/**
 * Answers as `taken` does, but refuses the first asks of the paths that end in `verb`, by each of
 * `refusals` in turn: with the daemon's code and words, or a null code for no answer.
 */
export function refusing(verb: string, ...refusals: Refusal[]) {
  return (path: string) => {
    const next = path.endsWith(verb) ? refusals.shift() : undefined;
    if (next === undefined) return taken(path);
    const [code, message] = next;
    return Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));
  };
}

export const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find(
    (b) => (b.getAttribute("aria-label") ?? b.textContent) === label,
  );

/** Whether `label`'s button can't be pressed; undefined for one that isn't drawn. */
export const isOff = (label: string) => {
  const found = button(label);
  return found && (found.disabled || found.getAttribute("aria-disabled") === "true");
};

/** The words that describe `element`, such as a field or a button. */
export const saidOf = (element: Element | undefined) =>
  (element?.getAttribute("aria-describedby") ?? "")
    .split(" ")
    .map((id) => document.getElementById(id)?.textContent)
    .join(" ");

/** Lets what was asked settle, and focus go back from what closed, which takes React Aria two frames. */
export const settle = () =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });

/** Presses `label`'s button and lets what it asked settle. */
export async function press(label: string) {
  const found = button(label);
  if (found === undefined) throw new Error(`no button "${label}"`);
  act(() => found.click());
  await settle();
}

const items = () => [...document.querySelectorAll<HTMLElement>("[role=menuitem]")];

/** Picks `label` in the page's menu, and lets what it opened settle. */
export async function choose(label: string) {
  await press("More");
  const found = items().find((item) => item.textContent === label);
  if (found === undefined) throw new Error(`nothing in the menu says "${label}"`);
  act(() => found.click());
  await settle();
}

/** What the page's menu has, and whether each is off; undefined where there is no menu. */
export async function acts() {
  if (button("More") === undefined) return undefined;
  await press("More");
  const found = items().map((item) => [
    item.textContent,
    item.getAttribute("aria-disabled") === "true",
  ]);
  act(() => {
    const key = { key: "Escape", bubbles: true };
    document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", key));
  });
  await settle();
  return found;
}

export function field(label: string): HTMLTextAreaElement {
  const found = [...document.querySelectorAll(".task-field")]
    .find((l) => l.querySelector("span")?.textContent === label)
    ?.querySelector("textarea");
  if (found == null) throw new Error(`no field "${label}"`);
  return found;
}

/** Gives the field `label` names `value`, as React hears it. */
export function fill(label: string, value: string) {
  const element = field(label);
  act(() => {
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(Object.getPrototypeOf(element), "value", value, element);
    element.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
