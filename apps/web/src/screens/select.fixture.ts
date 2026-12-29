import { act } from "react";
import { vi } from "vitest";

// happy-dom's document isn't an instance of its window's Document, by which React Aria looks for the
// focus that is inside a popover, and takes it for the popover where it finds none.
Object.assign(globalThis, { Document: document.constructor });

/** The button of the field `label` names. */
export const selectButton = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("[aria-haspopup=listbox]")].find((button) =>
    button.textContent.startsWith(`${label}: `),
  );

/** The choices of the list that is open; none while none is. */
export const choices = () => [...document.querySelectorAll<HTMLElement>(".select-item")];

/** The parts of each choice open: its name, its tag, and its note or why it can't be used. */
export const choiceWords = () =>
  choices().map((choice) =>
    [...choice.querySelectorAll(".select-item-label, .select-item-note")].map(
      ({ textContent }) => textContent,
    ),
  );

/** What is said under the field `label` names, as its button is described by it. */
export const saidUnder = (label: string) =>
  document.getElementById(selectButton(label)?.getAttribute("aria-describedby") ?? "")?.textContent;

/** Lets what was chosen settle, and focus go back from the list, which takes React Aria two frames. */
async function settle() {
  if (vi.isFakeTimers()) {
    await vi.advanceTimersByTimeAsync(20);
    return;
  }
  await new Promise((resolve) => setTimeout(resolve, 0));
  await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
}

export const press = (element: HTMLElement | undefined) =>
  act(async () => {
    element?.click();
    await settle();
  });

/** Opens the list of the field `label` names. */
export const openSelect = (label: string) => press(selectButton(label));

/** Opens the list of the field `label` names, and presses the first choice that starts with `name`. */
export async function choose(label: string, name: string) {
  await openSelect(label);
  await press(choices().find(({ textContent }) => textContent.startsWith(name)));
}
