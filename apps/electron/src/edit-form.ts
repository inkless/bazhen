import { field } from "./add-form.ts";
import { asking, escaped } from "./own-page.ts";

/** Where changing a computer stands. */
export interface Editing {
  /** What it is called until the change is kept. */
  readonly called: string;
  readonly name: string;
  readonly destination: string;
  readonly isTrying: boolean;
  /** Why nothing was changed. */
  readonly problem: string | null;
}

/** What the page to manage the computers holds while one is changed. */
export function editBody({ called, name, destination, isTrying, problem }: Editing): string {
  return `<main class="narrow"><h1>Edit ${escaped(called)}</h1>
<form class="fields" action="${asking("save")}">
${field("name", "Name", name, isTrying, ' maxlength="64" aria-describedby="name-help"')}
<p id="name-help">For this app only. The computer's own name, which its page and messages go by, is set in config.toml there. Leave this empty to go by that one again from the next connection on.</p>
${field("destination", "What you type after ssh", destination, isTrying, " required")}
<p role="status" class="${problem === null ? "" : "problem"}">${
    problem !== null
      ? escaped(problem)
      : isTrying
        ? "Connecting…"
        : "Changed only once the same Bazhen answers there."
  }</p>
<div><a id="cancel" class="button" href="${asking("cancel")}">Cancel</a><button class="button main"${isTrying ? " disabled" : ""}>Save</button></div>
</form></main>`;
}
