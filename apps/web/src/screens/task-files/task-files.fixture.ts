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
