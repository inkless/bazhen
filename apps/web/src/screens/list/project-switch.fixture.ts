import { act } from "react";

const button = () => document.querySelector<HTMLElement>(".project-switcher > button");
const rows = () => [...document.querySelectorAll<HTMLElement>("[role=dialog] .project-row")];

/** The project a page's switch is at. */
export const switchedTo = () => button()?.querySelector(".project-switcher-name")?.textContent;

/** Opens a page's switch of projects, and answers the names it offers. */
export function openSwitch(): string[] {
  act(() => button()?.click());
  return rows().map((row) => row.textContent);
}

/** Picks `name` in a page's switch of projects, and answers the names it offered. */
export function switchTo(name: string): string[] {
  const offered = openSwitch();
  const row = rows()[offered.indexOf(name)];
  if (row === undefined) throw new Error(`no project "${name}" to pick`);
  act(() => row.click());
  return offered;
}
