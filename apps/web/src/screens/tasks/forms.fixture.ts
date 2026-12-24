import { act } from "react";
import { wireId } from "../../subjects/subjects.fixture.ts";

const roleOf = (key: string, title: string) => ({
  key,
  title,
  description: `What a ${key} does.`,
  grants: [],
  singlePerTask: false,
  maxActiveTasks: null,
  needs: [],
  prompt: "",
  source: "builtin",
});

/** The roles the daemon has. */
export const ROLES = {
  roles: [roleOf("lead", "Lead"), roleOf("worker", "Worker")],
  problems: [],
  notices: [],
};

/** What the daemon answers a task's action, or the read of the roles, that it takes. */
export function taken(path: string) {
  if (path === "/v1/roles") return ROLES;
  const assignmentId = path.endsWith("/assign") ? wireId("asgn", 9) : null;
  return { eventIds: [], assignmentId, taskId: wireId("task", 4) };
}

const BUSY = Object.assign(new Error("too busy"), {
  problem: { code: "unavailable", message: "Bazhen is too busy to answer right now." },
});

/** Answers as `taken` does, but the daemon is too busy for each read of the roles. */
export const rolesBusy = (path: string) =>
  path === "/v1/roles" ? Promise.reject(BUSY) : taken(path);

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
  document.getElementById(element?.getAttribute("aria-describedby") ?? "")?.textContent;

/** Lets what was asked settle. */
export const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** Presses `label`'s button and lets what it asked settle. */
export async function press(label: string) {
  const found = button(label);
  if (found === undefined) throw new Error(`no button "${label}"`);
  act(() => found.click());
  await settle();
}

type Field = HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;

export function field(label: string): Field {
  const found = [...document.querySelectorAll(".task-field")]
    .find((l) => l.querySelector("span")?.textContent === label)
    ?.querySelector<Field>("input, select, textarea");
  if (found == null) throw new Error(`no field "${label}"`);
  return found;
}

/** Gives the field `label` names `value`, as React hears it. */
export function fill(label: string, value: string) {
  const element = field(label);
  act(() => {
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(Object.getPrototypeOf(element), "value", value, element);
    const type = element instanceof HTMLSelectElement ? "change" : "input";
    element.dispatchEvent(new Event(type, { bubbles: true }));
  });
}
