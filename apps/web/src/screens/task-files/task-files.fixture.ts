import type { FolderFile } from "../../subjects/task-files.ts";
import { ago } from "../fleet/fleet.fixture.ts";
import { taken } from "../tasks/forms.fixture.ts";

/** A file at `path` of a task's folder, written an hour ago, or what `over` makes of it. */
export const fileAt = (path: string, over: Partial<FolderFile> = {}): FolderFile => ({
  path,
  address: `tasks/LK-214/${path.split("/").map(encodeURIComponent).join("/")}`,
  bytes: 2_150,
  modifiedAt: ago(3600),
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
<p>Both keep it when a card is refused. <a href="https://example.com/">Where this is from</a>,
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
