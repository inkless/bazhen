import { act } from "react";

const typed = () => document.querySelector<HTMLInputElement>("[type=search]");

/** What is typed in the page's box; undefined where it has none. */
export const typedNow = () => typed()?.value;

/** Presses `key` where focus is, or in the page's box, and gives the words of what holds focus after. */
export function pressKey(key: string, isInBox = false) {
  if (isInBox) typed()?.focus();
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  act(() => void document.activeElement?.dispatchEvent(event));
  return document.activeElement === typed() ? "the box" : document.activeElement?.textContent;
}

/** Lets what is typed or chosen be searched for. */
export const searching = () => act(() => new Promise((resolve) => setTimeout(resolve, 250)));

/** Types `text` in the page's box, and lets it be searched for. */
export async function typeIn(text: string) {
  const field = typed();
  if (field === null) throw new Error("no box to type in");
  act(() => {
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(Object.getPrototypeOf(field), "value", text, field);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await searching();
}
