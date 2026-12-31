#!/bin/sh
# Makes a .dmg like the one `make desktop-files` makes, unsigned, but with a few tiny programs in it:
# `tests/signed/stand-in.sh <.dmg>`, on a Mac. Each lies where the real app has its own, so
# scripts/sign-mac.sh signs both alike.
set -eu
[ "$#" -eq 1 ] || { echo "usage: tests/signed/stand-in.sh <.dmg>" >&2; exit 2; }
work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/stand-in.XXXXXX")
app=$work/volume/Bazhen.app/Contents
framework=$app/Frameworks/Trial.framework
helper="$app/Frameworks/Bazhen Helper (Renderer).app/Contents"
mkdir -p "$app/MacOS" "$app/Resources/bazhen" "$framework/Versions/A/Libraries" \
  "$framework/Versions/A/Resources" "$helper/MacOS"

# `says <Info.plist> <name> <id> <kind>`
says() {
  plutil -create xml1 "$1"
  plutil -insert CFBundleExecutable -string "$2" "$1"
  plutil -insert CFBundleIdentifier -string "$3" "$1"
  plutil -insert CFBundlePackageType -string "$4" "$1"
  plutil -insert CFBundleShortVersionString -string 0.0.1 "$1"
  plutil -insert LSMinimumSystemVersion -string 13.0 "$1"
}
says "$app/Info.plist" Bazhen dev.bazhen.trial APPL
says "$helper/Info.plist" "Bazhen Helper (Renderer)" dev.bazhen.trial.helper APPL
says "$framework/Versions/A/Resources/Info.plist" Trial dev.bazhen.trial.framework FMWK

compile() {
  cc -arch arm64 -mmacosx-version-min=13.0 -x c - "$@"
}
in_framework=@rpath/Trial.framework/Versions/A
echo 'int inner(void) { return 42; }' |
  compile -dynamiclib -install_name "$in_framework/Libraries/libinner.dylib" \
    -o "$framework/Versions/A/Libraries/libinner.dylib"
echo 'int inner(void); int trial(void) { return inner(); }' |
  compile -dynamiclib -install_name "$in_framework/Trial" -o "$framework/Versions/A/Trial" \
    -x none "$framework/Versions/A/Libraries/libinner.dylib"
ln -s A "$framework/Versions/Current"
ln -s Versions/Current/Trial "$framework/Trial"
ln -s Versions/Current/Resources "$framework/Resources"
printf '%s\n' '#include <stdio.h>' \
  'int trial(void); int main(void) { return trial() == 42 ? puts("loaded") < 0 : 1; }' |
  compile -Wl,-rpath,@executable_path/../Frameworks -o "$app/MacOS/Bazhen" \
    -x none "$framework/Versions/A/Trial" "$framework/Versions/A/Libraries/libinner.dylib"
for program in "$helper/MacOS/Bazhen Helper (Renderer)" "$app/Resources/bazhen/bazhen" \
  "$app/Resources/bazhen/bazhen-daemon" "$app/Resources/bazhen/bazhen-holder" \
  "$app/Resources/bazhen/bazhen-hook"; do
  echo '#include <stdio.h>
int main(void) { return puts("runs") < 0; }' | compile -o "$program"
done
echo "a file that is no program" >"$app/Resources/bazhen/licences.txt"
ln -s /Applications "$work/volume/Applications"
echo "the window's look" >"$work/volume/.look"
hdiutil create -quiet -volname Bazhen -fs APFS -format UDZO -srcfolder "$work/volume" -ov "$1"
rm -r "$work"
