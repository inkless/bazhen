# @bazhen/web-ui

The design system: the tokens, the stylesheets, the bundled monospace faces (`font.ts`, with the
files and their licence notice in `font/`) and the one wrapper of each widget, for every web app.
It imports no app; `make lint` holds it to that (`scripts/lint-config.ts`), and to the rest of
`docs/standards/ui.md`.

## Its surface

Each module is its own entry point: an app imports the module by its file,
`@bazhen/web-ui/Button.tsx`, and the package's `exports` maps `./*` to `./src/*`. There is no
barrel. Every module a subpath reaches is the public surface, so a module meant only for the
package's own modules says so in its name, and no app imports it.

Tests and stories are not exported: the gallery in `apps/web` finds the stories by file pattern.
