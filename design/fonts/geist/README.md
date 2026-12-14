# Geist

The app's text face, taken unchanged from the release `font.json` pins: its repository, tag, asset
and the asset's sha256, and each file's path in the asset and sha256. `make fonts` writes the
files and their hashes from that release; don't edit them by hand.

- `Geist-Regular.woff2`, `Geist-Medium.woff2`, `Geist-SemiBold.woff2`, `Geist-Bold.woff2`: the
  weights 400, 500, 600 and 700 the type scale uses.
- `OFL.txt`: the release's licence, the SIL Open Font License 1.1. It reserves no font name.

`make check` holds every file here to its recorded sha256, and fails on a
file the pin doesn't record. `make fonts-verify` compares them with the release itself; CI's fonts
workflow runs it when this folder changes.

The web's stylesheet names the faces with an `@font-face` each, and the page ships the licence as
`fonts/Geist-OFL.txt`, both written by `make tokens`.
