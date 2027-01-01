// `make desktop-files`: the desktop app as the files people download, for the system this runs on, with
// the four programs of `make release-archive` in it, in target/desktop/. Nothing is published.
import { execFileSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  cpSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { Arch, type Configuration, Platform, build } from "electron-builder";
import { APP_ID } from "../apps/electron/src/app-id.ts";
import { FONT } from "../apps/electron/src/own-font.ts";
import { FILES, isWhole } from "../apps/electron/src/programs.ts";
import { appImage } from "./app-image.ts";
import { MAC, linuxFailures, macFailures } from "./desktop-checks.ts";
import { debVersion, versionOf } from "./desktop-version.ts";
import { isMain } from "./is-main.ts";

const ROOT = fileURLToPath(new URL("../", import.meta.url));
const APP = join(ROOT, "apps/electron");
const PACK = join(APP, "pack");
const TARGET = join(ROOT, "target/desktop");
/** What the files are made from, which goes once they are. */
const WORK = join(ROOT, "target/desktop-work");
const PROGRAM = "bazhen-desktop";
const SAYS = "Your agents and shells, in a window of their own";
const SITE = "https://bazhen.dev/";
/** Where its source is, and where people write. */
const REPOSITORY = "https://github.com/inkless/bazhen";

const ARCHES: Readonly<Record<string, readonly [arch: Arch, image: string]>> = {
  x64: [Arch.x64, "x86_64"],
  arm64: [Arch.arm64, "arm64"],
};

/** Debian's packages with the libraries Electron's program asks for. */
const DEPENDS = [
  "libc6 (>= 2.34)",
  "libasound2t64 | libasound2",
  "libatk-bridge2.0-0",
  "libatk1.0-0",
  "libatspi2.0-0",
  "libcairo2",
  "libcups2",
  "libdbus-1-3",
  "libexpat1",
  "libgbm1",
  "libglib2.0-0",
  "libgtk-3-0",
  "libnspr4",
  "libnss3",
  "libpango-1.0-0",
  "libudev1",
  "libx11-6",
  "libxcb1",
  "libxcomposite1",
  "libxdamage1",
  "libxext6",
  "libxfixes3",
  "libxkbcommon0",
  "libxrandr2",
  // Not linked, but opened: for notifications, and for links to the browser.
  "libnotify4",
  "xdg-utils",
  // Bazhen's own, which asks GitHub with it for a newer version.
  "curl",
];

/** Copies a file so that only its owner may change it, whatever the checkout lets others do. */
function copy(from: string, to: string): void {
  copyFileSync(from, to);
  chmodSync(to, 0o644);
}

/** Puts Bazhen's programs, out of the one archive in target/archive, in the new folder `folder`. */
function addPrograms(folder: string): void {
  const archives = join(ROOT, "target/archive");
  const [archive, ...more] = readdirSync(archives);
  if (archive === undefined || more.length > 0) {
    throw new Error(`${archives} has to hold one archive: run make release-archive`);
  }
  mkdirSync(folder, { recursive: true });
  execFileSync("tar", ["-xzf", join(archives, archive), "-C", folder, "--strip-components=1"]);
  const held = readdirSync(folder).toSorted().join(" ");
  if (held !== FILES.toSorted().join(" ") || !isWhole(folder)) {
    throw new Error(`${archive} holds ${held}, and the app looks for ${FILES.join(" ")}`);
  }
}

/** Puts what goes into the app's archive in the folder `folder`: its built code, and no other's. */
function addCode(folder: string, version: string): void {
  const built = join(APP, "dist");
  cpSync(built, join(folder, "dist"), {
    recursive: true,
    filter: (path) =>
      statSync(path).isDirectory() ? path !== join(built, "install") : /\.c?js$/.test(path),
  });
  copyFileSync(join(ROOT, "design/fonts/geist", FONT), join(folder, FONT));
  const { type, main, productName, license } = JSON.parse(
    readFileSync(join(APP, "package.json"), "utf8"),
  );
  const manifest = {
    name: PROGRAM,
    productName,
    version,
    description: SAYS,
    homepage: SITE,
    license,
    type,
    main,
    // What electron-builder names the launcher entry by.
    desktopName: `${APP_ID}.desktop`,
  };
  writeFileSync(join(folder, "package.json"), `${JSON.stringify(manifest, null, 2)}\n`);
}

/** The licences that go beside the app's archive. Electron's and Chromium's come with Electron. */
const LICENCES: Readonly<Record<string, string>> = {
  "LICENSE-MIT": "LICENSE-MIT.txt",
  "LICENSE-APACHE": "LICENSE-APACHE.txt",
  "design/fonts/geist/OFL.txt": "Geist-OFL.txt",
};

const COPYRIGHT = `Bazhen, ${REPOSITORY}
Licensed under MIT OR Apache-2.0.

The licences are in /opt/Bazhen:
  resources/LICENSE-MIT.txt, resources/LICENSE-APACHE.txt   Bazhen's own
  resources/bazhen/licences.txt                             what is in Bazhen's programs and its page
  resources/Geist-OFL.txt                                   the typeface Geist
  LICENSE.electron.txt                                      Electron
  LICENSES.chromium.html                                    Chromium, and all that comes with it
`;

function configuration(electronVersion: string, version: string): Configuration {
  const licences = Object.values(LICENCES).map((name) => ({ from: join(WORK, name), to: name }));
  return {
    appId: APP_ID,
    productName: "Bazhen",
    // The one `make desktop-program` downloaded, by the checksums of its package.
    electronVersion,
    electronDist: join(APP, "node_modules/electron/dist"),
    directories: { output: join(WORK, "out"), buildResources: PACK },
    files: ["**/*"],
    asar: true,
    npmRebuild: false,
    publish: null,
    extraResources: [{ from: join(WORK, "bazhen"), to: "bazhen" }, ...licences],
    electronFuses: {
      runAsNode: false,
      enableNodeOptionsEnvironmentVariable: false,
      enableNodeCliInspectArguments: false,
      grantFileProtocolExtraPrivileges: false,
      onlyLoadAppFromAsar: true,
      enableEmbeddedAsarIntegrityValidation: true,
    },
    // Of Electron's own folder, what isn't the app's.
    afterPack: ({ appOutDir }) => {
      for (const extra of [
        "resources/default_app.asar",
        "Bazhen.app/Contents/Resources/default_app.asar",
        "version",
      ]) {
        rmSync(join(appOutDir, extra), { force: true });
      }
      return Promise.resolve();
    },
    mac: {
      artifactName: `Bazhen-${version}-\${arch}.\${ext}`,
      category: "public.app-category.developer-tools",
      icon: join(APP, "bazhen.icns"),
      minimumSystemVersion: MAC,
      // Of its own accord it leaves out what follows a +.
      bundleShortVersion: version,
      extendInfo: {
        NSMicrophoneUsageDescription:
          "A program in one of Bazhen's terminals wants to use the microphone.",
      },
      // We sign it ourselves, once it is whole.
      identity: null,
    },
    dmg: {
      title: "Bazhen",
      // Else it has a picture.
      backgroundColor: "#ffffff",
      window: { width: 540, height: 300 },
      iconSize: 96,
      contents: [
        { x: 150, y: 130, type: "file" },
        { x: 390, y: 130, type: "link", path: "/Applications" },
      ],
      writeUpdateInfo: false,
    },
    linux: {
      executableName: PROGRAM,
      icon: join(WORK, "icons"),
      category: "Development",
      syncDesktopName: true,
    },
    deb: {
      artifactName: `${PROGRAM}_${version}_\${arch}.\${ext}`,
      // No one's own address: this is where people write.
      maintainer: `The Bazhen authors <${REPOSITORY}/issues>`,
      packageCategory: "devel",
      synopsis: SAYS,
      description:
        "Bazhen runs coding agents and shells in terminals of their own, which go on when the app is closed.",
      depends: DEPENDS,
      // Else electron-builder names one that systems no longer have.
      recommends: [],
      afterInstall: join(PACK, "after-install.sh"),
      afterRemove: join(PACK, "after-remove.sh"),
      appArmorProfile: join(WORK, "apparmor-profile"),
      // electron-builder leaves out the commit that a build between releases names. The last one counts.
      fpm: [
        "--version",
        debVersion(version),
        `${join(WORK, "copyright")}=/usr/share/doc/${PROGRAM}/copyright`,
      ],
    },
  };
}

const OUT = join(WORK, "out");

/** Has electron-builder make `targets`, of the app in the folder `prepackaged` where that is given. */
const pack = (
  config: Configuration,
  platform: Platform,
  arch: Arch,
  targets: readonly string[],
  prepackaged?: string,
) =>
  build({
    projectDir: join(WORK, "app"),
    config,
    publish: "never",
    targets: platform.createTarget([...targets], arch),
    ...(prepackaged !== undefined && { prepackaged }),
  });

/** The one in the folder electron-builder writes to whose name `is` that of what it was to make. */
function made(is: RegExp): string {
  const [name, ...more] = readdirSync(OUT).filter((one) => is.test(one));
  if (name === undefined || more.length > 0) {
    throw new Error(`electron-builder made ${readdirSync(OUT).join(" and ") || "nothing"}`);
  }
  return join(OUT, name);
}

async function linuxFiles(config: Configuration, version: string): Promise<void> {
  const [arch, image] = ARCHES[process.arch] ?? [];
  if (arch === undefined) throw new Error(`the app isn't packed for ${process.arch}`);
  await pack(config, Platform.LINUX, arch, ["dir"]);
  const unpacked = join(WORK, "unpacked");
  renameSync(made(/-unpacked$/), unpacked);
  // First, as the .deb's step adds the .deb's profile to that folder.
  const file = join(TARGET, `Bazhen-${version}-${image}.AppImage`);
  await appImage(unpacked, join(WORK, "AppDir"), file, arch);
  await pack(config, Platform.LINUX, arch, ["deb"], unpacked);
  const deb = made(/\.deb$/);
  renameSync(deb, join(TARGET, basename(deb)));
}

/** Macs with Apple's own processors alone. Both files hold the one app that is signed here. */
async function macFiles(config: Configuration): Promise<void> {
  if (process.arch !== "arm64") throw new Error(`the app isn't packed for ${process.arch}`);
  await pack(config, Platform.MAC, Arch.arm64, ["dir"]);
  const app = join(made(/^mac/), "Bazhen.app");
  // By no one, as in apps/electron/src/install/mac.ts: a Mac starts nothing unsigned. Bazhen's programs
  // in its Resources are part of what is signed, and stay as they were built.
  execFileSync("codesign", ["--force", "--deep", "--sign", "-", app], { stdio: "inherit" });
  await pack(config, Platform.MAC, Arch.arm64, ["zip", "dmg"], app);
  for (const file of [made(/\.zip$/), made(/\.dmg$/)])
    renameSync(file, join(TARGET, basename(file)));
}

if (isMain(import.meta)) {
  const isMac = process.platform === "darwin";
  if (!isMac && process.platform !== "linux") throw new Error("the app is for Linux and the Mac");
  process.umask(0o022);
  for (const folder of [WORK, TARGET]) {
    rmSync(folder, { recursive: true, force: true });
    mkdirSync(folder, { recursive: true });
  }
  const bazhen = join(WORK, "bazhen");
  addPrograms(bazhen);
  const own = JSON.parse(readFileSync(join(APP, "package.json"), "utf8"));
  const said = execFileSync(join(bazhen, "bazhen"), ["--version"], { encoding: "utf8" });
  const version = versionOf(said, own.version);
  addCode(join(WORK, "app"), version);
  for (const [from, to] of Object.entries(LICENCES)) copy(join(ROOT, from), join(WORK, to));
  mkdirSync(join(WORK, "icons"));
  copy(join(PACK, "icons/512.png"), join(WORK, "icons/512.png"));
  copy(join(PACK, "apparmor-profile"), join(WORK, "apparmor-profile"));
  writeFileSync(join(WORK, "copyright"), COPYRIGHT);
  const config = configuration(own.devDependencies.electron, version);
  await (isMac ? macFiles(config) : linuxFiles(config, version));

  const check = isMac ? macFailures : linuxFailures;
  const failures = await check(TARGET, join(WORK, "checked"), version, bazhen);
  if (failures.length > 0) {
    console.error(`Not fit to be downloaded:\n${failures.map((f) => `  - ${f}`).join("\n")}`);
    process.exit(1);
  }
  rmSync(WORK, { recursive: true });
  for (const name of readdirSync(TARGET)) {
    console.log(`${join(TARGET, name)}: ${statSync(join(TARGET, name)).size} bytes`);
  }
}
