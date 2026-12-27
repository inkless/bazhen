# Icons

The icon set of every Bazhen client: a subset of [Lucide](https://lucide.dev)'s SVGs, copied byte
for byte from the `lucide-static` release `lucide.json` pins. Lucide is under the ISC licence, and
its Feather-derived icons under the MIT licence; `LICENSE` is upstream's file whole.

The web client's `Icon` draws these through `packages/web-ui/src/icons.generated.tsx`, which
`make icons` writes from them. Native clients read the SVGs themselves.

## Icons

- Marks and chrome: `check`, `x`, `plus`, `minus`, `search`, `menu`, `ellipsis`, `external-link`,
  `copy`, `trash-2`, `settings`, `keyboard`, `pin`, `grip-vertical`, `panel-left`, `panel-right`,
  `panel-bottom`, `maximize-2`, `minimize-2`.
- Direction: `chevron-up`, `chevron-down`, `chevron-left`, `chevron-right`, `arrow-left`,
  `arrow-right`.
- Status: `info`, `circle-alert`, `triangle-alert`, `circle-check`, `circle-x`, `loader-circle`.
- Product: `diamond`, `square-terminal`, `list-checks`, `file-text`, `file-diff`, `folder`, `git-branch`,
  `git-pull-request`.
- Theme: `sun`, `moon`, `monitor`.
- Roles, which a role file picks from: `flag`, `hammer`, `eye`, `compass`, `flask-conical`, `bug`,
  `book-open`, `pen-line`, `shield`, `star`.

## Adding an icon

1. Copy its SVG, as it is, from the pinned release (`npm pack lucide-static@<version>` holds them
   in `package/icons/`).
2. Add its name to the list above.
3. Run `make icons`, then `make icons-verify` to see the file equals upstream's.

`make icons-verify` fails on a file the release lacks: an icon of Bazhen's own (24 grid, 2px stroke,
round caps and joins) needs the exemption added with the first one.

## Updating Lucide

Change `version` and `integrity` in `lucide.json` (`npm view lucide-static@<version>
dist.integrity`), replace `LICENSE` with the release's, and run `make icons-verify`. It names each
vendored file that differs from the new release; copy those over, and run `make icons`.
