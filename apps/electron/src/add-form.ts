import { asking, escaped, ownPage } from "./own-page.ts";

/** Where adding a computer stands. */
export interface Adding {
  readonly destination: string;
  /** The name to ask for, where the computer has none; null where it isn't asked. */
  readonly name: string | null;
  readonly isTrying: boolean;
  /** Why it wasn't added. */
  readonly problem: string | null;
}

export const NOT_ADDING: Adding = { destination: "", name: null, isTrying: false, problem: null };

const field = (name: string, label: string, value: string, isOff: boolean, more = "") =>
  `<label for="${name}">${label}</label>
<input id="${name}" name="${name}" value="${escaped(value)}" autocomplete="off" autocapitalize="off" spellcheck="false" required${
    isOff ? " readonly" : ""
  }${more}>`;

/** What the form holds, `hasStrip` where there is a strip to remove a computer from. */
export function addBody(
  { destination, name, isTrying, problem }: Adding,
  hasStrip: boolean,
): string {
  const isNamed = name !== null;
  return `<main><h1>Add a computer</h1>
<form action="${asking("connect")}">
${field("destination", "What you type after ssh", destination, isTrying || isNamed, isNamed ? "" : ' autofocus placeholder="my-dev-box"')}
${isNamed ? field("name", "Name", name, isTrying, ' maxlength="64" autofocus') : ""}
<p role="status" class="${problem === null ? "" : "problem"}">${
    problem !== null
      ? escaped(problem)
      : isTrying
        ? "Connecting…"
        : isNamed
          ? "It has no name of its own yet. This one is for this app."
          : "Bazhen must be installed there. Your own ssh login is used: no code, no port."
  }</p>
<div><a id="cancel" class="button" href="${asking("cancel")}">Cancel</a><button class="button"${isTrying ? " disabled" : ""}>Add</button></div>
</form>${
    hasStrip ? '\n<p class="foot">To remove a computer later, right-click it in the strip.</p>' : ""
  }</main>`;
}

const STYLE = `
body { display: grid; place-items: center; background: var(--ground); color: var(--text); }
main { width: min(380px, 100vw - 48px); }
form { display: flex; flex-direction: column; gap: 8px; }
label { font: var(--label); }
input { box-sizing: border-box; width: 100%; min-height: 36px; margin-bottom: 4px; padding: 0 8px;
  border: 1px solid color-mix(in oklab, var(--ground), var(--text) 55%); border-radius: 4px;
  background: var(--ground); color: inherit; font: var(--field); }
input:focus-visible { outline: none; }
input[readonly] { opacity: .65; }
p { color: color-mix(in oklab, var(--text), var(--ground) 32%); overflow-wrap: anywhere; }
.problem { color: light-dark(oklch(0.534 0.181 32.8), oklch(0.719 0.177 35)); }
form > div { display: flex; justify-content: flex-end; gap: 8px; margin-top: 12px; }
button.button { border-color: var(--text); background: var(--text); color: var(--ground); }
button.button:hover { background: color-mix(in oklab, var(--text), var(--ground) 16%); }
button:disabled { opacity: .5; }
.foot { margin-top: 24px; padding-top: 12px; border-top: 1px solid var(--line); }`;

/** The form's page. What it holds is put in it after, as it changes. */
export const addPage = (): string => ownPage("", STYLE, { title: "Add a computer", hasForm: true });
