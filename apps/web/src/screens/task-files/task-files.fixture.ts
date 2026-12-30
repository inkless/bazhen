import { asksLevel, fileRow, levelsOf, shelfOf } from "../../subjects/notebook-level.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import type { PageDecisions } from "@bazhen/protocol/web";
import type { FolderFile, NotebookFolder } from "../../subjects/task-files.ts";
import { ago } from "../fleet/fleet.fixture.ts";
import { taken } from "../tasks/forms.fixture.ts";

/** A file at `path` of a task's folder, written an hour ago, or what `over` makes of it. */
export const fileAt = (path: string, over: Partial<FolderFile> = {}): FolderFile => ({
  path,
  address: `tasks/LK-214/${path.split("/").map(encodeURIComponent).join("/")}`,
  bytes: 2_150,
  modifiedAt: ago(3600),
  kept: false,
  ...over,
});

/**
 * Answers a task's list of files with `files`, and a read of each with what `texts` says it holds,
 * by its path; any other path as `taken` does.
 */
export const holding =
  (files: readonly FolderFile[], texts: Readonly<Record<string, unknown>> = {}, more = false) =>
  (path: string) => {
    if (path.endsWith("/files")) return { files, more };
    const asked = files.find(({ address }) => path === `/v1/files/${address}`);
    return asked === undefined ? taken(path) : texts[asked.path];
  };

/**
 * Answers as `holding`, those of `files` at `paths` pinned until one is unpinned, which none is then until
 * one is pinned again; either is refused where `whyNot` says so.
 */
export function pinning(files: readonly FolderFile[], paths: readonly string[], whyNot?: string) {
  const those = paths.map((path) => fileAt(path).address);
  let pinned = those;
  return (path: string) => {
    if (path.endsWith("/files")) return { files, more: false, pinned };
    if (path !== "/v1/notebook-pins") return holding(files)(path);
    if (whyNot !== undefined) {
      const problem = { code: "internal", message: whyNot };
      return Promise.reject(Object.assign(new Error(whyNot), { problem }));
    }
    pinned = pinned.length === 0 ? those : [];
    return { pinned: pinned.length > 0 };
  };
}

/** Answers what folder an agent keeps its own notes in with `folder`, and all else as `holding` does. */
export const keepingNotes =
  (folder: string | null, files: readonly FolderFile[], more = false) =>
  (path: string) =>
    path.endsWith("/notes-folder")
      ? { folder, path: null, set: folder !== null, presetFolder: null }
      : holding(files, {}, more)(path);

/** An agent's folder that is none until it was read once, and `folder` with `files` from then on, as once it was set. */
export function notesOnceSet(folder: string, files: readonly FolderFile[]) {
  const asked = new Map<string, number>();
  return (path: string) => {
    const before = asked.get(path) ?? 0;
    asked.set(path, before + 1);
    return before === 0 ? keepingNotes(null, [])(path) : keepingNotes(folder, files)(path);
  };
}

const NOTEBOOK = "/v1/notebook/";

/**
 * Answers a read of each of `files` in the notebook with the folder they are in, LK-214's or what `over`
 * makes of it, and what each holds as `holding` does. It refuses any other file as the daemon does.
 */
export const shelving =
  (
    files: readonly FolderFile[],
    texts: Readonly<Record<string, unknown>> = {},
    over: Partial<NotebookFolder> = {},
  ) =>
  (path: string) => {
    if (asksLevel(path)) return levelsOf(shelved(files, over))(path);
    if (!path.startsWith(NOTEBOOK)) return holding(files, texts)(path);
    const address = path.slice(NOTEBOOK.length);
    if (!files.some((file) => file.address === address)) {
      const problem = { code: "not_found", message: "no such file" };
      return Promise.reject(Object.assign(new Error(problem.message), { problem }));
    }
    return { address, folder: { ...OF, files, more: false, ...over } };
  };

/** LK-214's folder, as the notebook says whose it is. */
const OF = {
  path: "tasks/LK-214",
  project: null,
  below: "LK-214",
  task: { id: wireId("task", 1), shortId: "LK-214", title: "Keep the cart" },
};

/** The levels of the notebook that holds `files`, all in LK-214's folder or in what `over` makes of it. */
function shelved(files: readonly FolderFile[], over: Partial<NotebookFolder>) {
  const { path, project, task, below } = { ...OF, ...over };
  const whole = below === "" || project === null ? path : path.slice(0, -(below.length + 1));
  const rows = files.map(({ address, bytes, modifiedAt }) => ({
    ...fileRow(decodeURIComponent(address)),
    address,
    file: { bytes, modifiedAt },
  }));
  return shelfOf(rows, {
    [whole]: { project },
    [path]: { task, ...(path === whole && { project }) },
  });
}

/** Answers what is asked of agents' own folders, their files at `own/`, as `own` does, and the rest as `task` does. */
export const eitherOf =
  (task: (path: string) => unknown, own: (path: string) => unknown) => (path: string) =>
    /^\/v1\/(agents|files\/own)\//.test(path) ? own(path) : task(path);

const bytes = (base64: string) => Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));

/** A picture of a page as an agent takes one, 720 by 400 pixels. */
export const PICTURE = new Blob([
  bytes(
    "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",
  ),
]);

/** A plan as an agent writes one, with a part of each kind that is drawn. */
export const PLAN = `# Keep the cart when a payment fails

## Summary

The cart is cleared as the payment **starts**. It is cleared once the payment is *through* instead,
so a refused card leaves it as it was. See [the notes](notes.md) and
[how the bank says no](https://example.com/refusals).

## Steps

- [x] Find where the cart is cleared
- [x] Clear it after \`payment.settled\`
- [ ] Show the bank's reason beside the card
- [ ] Test a refused card and a lost connection

## What changes

| Payment      | Before        | After         |
| ------------ | ------------- | ------------- |
| Goes through | Cart is empty | Cart is empty |
| Is refused   | Cart is empty | Cart is kept  |

\`\`\`js
on("payment.settled", () => cart.clear());
\`\`\`

> The bank's own words are for the log, not for the page.

1. Merge the fix
2. Watch the refusals for a day
   - in the log
   - on the board

![The cart after a refusal](files/after.png)

<details><summary>Left out</summary>Coupons</details>
`;

/** A web page with charts, which has a dark side of its own. */
export const CHARTS_IN_HTML = `<!doctype html><meta name="viewport" content="width=device-width">
<style>
  :root { color-scheme: light dark }
  body { font: 16px/1.5 system-ui; margin: 0 auto; padding: 24px; max-width: 760px;
    color: light-dark(#222, #ddd); background: light-dark(#fff, #181a1d) }
  img { border: 9px solid red } a { color: red; float: right }
</style>
<h1>How a payment goes</h1>
<p>A card is either taken or refused.</p>
<pre class="mermaid">
flowchart LR
  A[Pay] --> B{Taken?}
  B -->|yes| C[Clear<br>the cart]
  B -->|no| D[Keep the cart]
</pre>
<h2>Why cards are refused</h2>
<pre class="mermaid">
pie
  "No funds" : 52
  "Expired" : 31
  "Not known" : 17
</pre>
<h2>With a mistake</h2>
<pre class="mermaid">
flowchart LR
  A[Pay] --> B{Taken?}
  B --> [Keep the cart
</pre>
<p>That is all.</p>`;

/** A page with a chart of each kind that is drawn its own way, and of each that isn't drawn. */
export const CHARTS = `# How a payment goes

A card is either taken or refused, and the cart is kept until it is known which.

\`\`\`mermaid
flowchart LR
  A[Pay] --> B{Taken?}
  B -->|yes| C[Clear the cart]
  B -->|no| D[Keep the cart]
  D --> E[Say why] --> A
\`\`\`

## Who says what

\`\`\`mermaid
sequenceDiagram
  participant S as Shop
  participant B as Bank
  S->>B: Take 40.00
  B-->>S: Refused
  Note over S: The cart is kept
\`\`\`

## Every step of it

\`\`\`mermaid
flowchart LR
  a[Cart opened] --> b[Address given] --> c[Card given] --> d[Bank asked] --> e[Bank answers] --> f[Payment settled] --> g[Cart cleared] --> h[Order packed] --> i[Order sent]
\`\`\`

## Why cards are refused

\`\`\`mermaid
pie
  "No funds" : 52
  "Expired" : 31
  "Not known" : 17
\`\`\`

## With a mistake

\`\`\`mermaid
flowchart LR
  A[Pay] --> B{Taken?}
  B --> [Keep the cart
\`\`\`

## Too large

\`\`\`mermaid
flowchart LR
  ${Array.from({ length: 80 }, (_, i) => `a${i}`).join(" & ")} --> ${Array.from({ length: 80 }, (_, i) => `b${i}`).join(" & ")}
\`\`\`
`;

/** A page of HTML as an agent writes one to compare two ways, with a script that isn't to run. */
export const PAGE = `<!doctype html>
<html lang="en">
<head>
<title>Two ways to keep the cart</title>
<style>
  body { font: 16px/1.5 system-ui; margin: 24px; }
  .ways { display: grid; grid-template-columns: repeat(auto-fit, minmax(240px, 1fr)); gap: 16px; }
  .way { border: 1px solid #bbb; border-radius: 12px; padding: 16px; }
  .bar { height: 12px; border-radius: 6px; background: #3b62d0; }
</style>
</head>
<body>
<h1>Two ways to keep the cart</h1>
<p>Both keep it when a card is refused. <a href="../plan.md">The plan</a> has the steps.
See also <a href="https://example.com/">where this is from</a>
and <a href="#pick">what I'd pick</a>.</p>
<div class="ways">
  <section class="way"><h2>Clear it later</h2><div class="bar" style="width: 35%"></div>
    <p>One change, in the step that settles the payment.</p></section>
  <section class="way"><h2>Copy it first</h2><div class="bar" style="width: 80%"></div>
    <p>Three changes, and a copy to clean up after.</p></section>
</div>
<h2 id="pick">What I'd pick</h2>
<p>Clear it later. <span id="out">No script ran.</span></p>
<script>document.getElementById("out").textContent = "A script ran.";</script>
</body>
</html>
`;

/** A page that asks for three decisions, as an agent marks them. */
export const ASKING = `<!doctype html>
<html lang="en">
<head>
<title>Keep the cart: what to decide</title>
<style>
  body { font: 16px/1.5 system-ui; margin: 24px; max-width: 720px; }
  table { border-collapse: collapse; }
  td { border: 1px solid #bbb; padding: 8px 12px; }
</style>
</head>
<body>
<h1>Keep the cart: what to decide</h1>
<p>A refused card empties the cart today. Three things are yours to say before it is built.</p>
<h2 data-decision="When is the cart cleared?">When is the cart cleared?</h2>
<p data-option="Once it is paid: a refused card leaves it as it was (recommended)">Once it is paid is one change, in the step that settles the payment.</p>
<p data-option="After a day: a copy is kept and cleaned up">After a day needs a copy, and something that cleans it up.</p>
<h2 data-decision="Does the bank's reason show?">Does the bank's reason show?</h2>
<table>
  <tr data-option="Yes: beside the card (recommended)"><td>Yes</td><td>Beside the card, in the bank's own words.</td></tr>
  <tr data-option="No"><td>No</td><td>Only that it was refused.</td></tr>
</table>
<h2 data-decision="Who hears of a refused card?">Who hears of a refused card?</h2>
<ul>
  <li data-option="Nobody">Nobody: it is in the log.</li>
  <li data-option="Support: by mail, once a day">Support, once a day.</li>
</ul>
</body>
</html>
`;

/** What the daemon reads in `ASKING`. */
export const ASKS: Omit<PageDecisions, "address"> = {
  decisions: [
    {
      number: 1,
      question: "When is the cart cleared?",
      shown: "1".repeat(64),
      options: [
        { label: "Once it is paid", why: "a refused card leaves it as it was", recommended: true },
        { label: "After a day", why: "a copy is kept and cleaned up", recommended: false },
      ],
    },
    {
      number: 2,
      question: "Does the bank's reason show?",
      shown: "2".repeat(64),
      options: [
        { label: "Yes", why: "beside the card", recommended: true },
        { label: "No", why: null, recommended: false },
      ],
    },
    {
      number: 3,
      question: "Who hears of a refused card?",
      shown: "3".repeat(64),
      options: [
        { label: "Nobody", why: null, recommended: false },
        { label: "Support", why: "by mail, once a day", recommended: false },
      ],
    },
  ],
  mistakes: [],
};
