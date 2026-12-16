# Geist

The app's text face, taken unchanged from the release `font.json` pins: its repository, tag, asset
and the asset's sha256, and each file's path in the asset and sha256. `make fonts` writes the
files and their hashes from that release; don't edit them by hand.

- `Geist-Variable.woff2`, the release's `Geist[wght].woff2`: every weight from 100 to 900, so the
  type scale's 650 and 750 are drawn, not rounded to a static face. Its default instance has
  Regular's metrics, which the fallback is fitted to.
- `OFL.txt`: the release's licence, the SIL Open Font License 1.1. It reserves no font name.

`make check` holds every file here to its recorded sha256, and fails on a
file the pin doesn't record. `make fonts-verify` compares them with the release itself; CI's fonts
workflow runs it when this folder changes.

The web's stylesheet names the faces with an `@font-face` each, and the page ships the licence as
`fonts/Geist-OFL.txt`, both written by `make tokens`.
