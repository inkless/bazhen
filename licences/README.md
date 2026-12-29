# Licences that don't come with their package

A crate that is in Bazhen's programs and brings no licence text has its maker's here, unchanged, for
the `licences.txt` of a release (`scripts/licences.ts`). `KEPT` there names each with its version: a
new version stops the release until somebody has looked again.

- `graviola/LICENSE`: graviola 0.4.1, from <https://github.com/ctz/graviola/blob/7763d0cc617d6f5f66c3bc0fe9b3d8581d781b6a/LICENSE>,
  the commit the crate says it was published from.

Two grammars that code is coloured by in the page aren't in the notice of the package they come from,
tm-grammars. `KEPT` in `scripts/page-licences.ts` names each with the address of the grammar: another
one stops the web build until somebody has looked again.

- `toml.tmbundle/README.mdown`: from <https://github.com/textmate/toml.tmbundle/blob/e82b64c1e86396220786846201e9aa3f0a2d9ca2/README.mdown>.
  It gives its licence in words of its own.
- `yaml.tmbundle/YAML-license.txt`: from <https://github.com/textmate/yaml.tmbundle/blob/e54ceae3b719506dba7e481a77cea4a8b576ae46/Syntaxes/YAML-license.txt>.
  It lies beside the grammar, and so stands in place of what the README there says.

The runtime that Bazhen's AppImage begins with is a ready program of the AppImage project's, with other
people's code in it. `appimage-runtime/` has the licence of each, unchanged, and goes into the AppImage
(`scripts/app-image.ts`, which names the runtime): another runtime needs them looked at again.
`appimage-runtime/README.txt` says where the sources are.
