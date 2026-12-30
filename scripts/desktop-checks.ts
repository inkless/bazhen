// What `make desktop-files` looks at in the finished files, each unpacked again as a person's computer
// would: none is right because the settings it was made by are.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { lstatSync, mkdirSync, readFileSync, readdirSync, readlinkSync, rmSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { listPackage } from "@electron/asar";
import { FuseV1Options, getCurrentFuseWire } from "@electron/fuses";
import { APP_ID } from "../apps/electron/src/app-id.ts";
import { launcherEntry } from "../apps/electron/src/install/entry.ts";
import { FONT } from "../apps/electron/src/own-font.ts";
import { FILES, isWhole } from "../apps/electron/src/programs.ts";
import { filesAt, thisBuilder, traceFailures } from "./builder-traces.ts";
import { debVersion } from "./desktop-version.ts";
import { isMacProgram, systemOf, unsigned } from "./mac-programs.ts";

const at = (path: string) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const ELECTRON = at("apps/electron/node_modules/electron/dist");
const PROGRAM = "bazhen-desktop";
/** The first macOS the app is for. */
export const MAC = "13.0";

/** The switches in Electron's program, each as it has to be. The last two are as Electron has them. */
const FUSES: readonly [fuse: FuseV1Options, name: string, isOn: boolean][] = [
  [FuseV1Options.RunAsNode, "runAsNode", false],
  [FuseV1Options.EnableNodeOptionsEnvironmentVariable, "nodeOptions", false],
  [FuseV1Options.EnableNodeCliInspectArguments, "nodeCliInspect", false],
  [FuseV1Options.GrantFileProtocolExtraPrivileges, "grantFileProtocolExtraPrivileges", false],
  [FuseV1Options.OnlyLoadAppFromAsar, "onlyLoadAppFromAsar", true],
  [FuseV1Options.EnableEmbeddedAsarIntegrityValidation, "embeddedAsarIntegrityValidation", true],
  [FuseV1Options.EnableCookieEncryption, "cookieEncryption", false],
  [FuseV1Options.LoadBrowserProcessSpecificV8Snapshot, "browserV8Snapshot", false],
];

/** Which of `FUSES` isn't as it has to be in the finished `program`. */
export async function fuseFailures(program: string): Promise<string[]> {
  const wire = await getCurrentFuseWire(program);
  // The program has each as a digit.
  const digit = (fuse: FuseV1Options) => String.fromCharCode(Number(wire[fuse]));
  return FUSES.filter(([fuse, , isOn]) => digit(fuse) !== (isOn ? "1" : "0")).map(
    ([, name, isOn]) => `${program}: the fuse ${name} isn't ${isOn ? "on" : "off"}`,
  );
}

/** What the app's archive holds, by the sources: each file of the app that is no test's, built. */
export function codeOf(sources: readonly string[]): string[] {
  const built = sources
    .filter((name) => /\.c?ts$/.test(name) && !name.endsWith(".test.ts"))
    .filter((name) => !name.startsWith("install/"))
    .map((name) => `dist/${name.replace(/ts$/, "js")}`);
  return ["package.json", FONT, ...built].toSorted();
}

function archiveFailures(asar: string): string[] {
  const root = at("apps/electron/src");
  const due = new Set(codeOf(filesAt(root).map((file) => relative(root, file))));
  const held = listPackage(asar, { isPack: false }).map((path) => path.replace(/^\//, ""));
  // It lists its folders too.
  const files = held.filter((path) => !held.some((other) => other.startsWith(`${path}/`)));
  return [
    ...files.filter((path) => !due.has(path)).map((path) => `${asar} holds ${path}`),
    ...[...due].filter((path) => !files.includes(path)).map((path) => `${asar} lacks ${path}`),
  ];
}

const hashOf = (data: Buffer) => createHash("sha256").update(data).digest("hex");

/** Where Electron's program has its fuses, for as many bytes as there may be of them. */
const FUSE_WIRE = "dL7pKGdnNz796PbbjQWNKmHXBZaB9tsX";
const WIRE_LENGTH = 64;

/** `program` with its fuses blanked, so that it compares with one whose fuses are others. */
function withoutFuses(program: Buffer): Buffer {
  const blank = Buffer.from(program);
  for (let from = blank.indexOf(FUSE_WIRE); from >= 0; from = blank.indexOf(FUSE_WIRE, from + 1)) {
    blank.fill(0, from + FUSE_WIRE.length, from + FUSE_WIRE.length + WIRE_LENGTH);
  }
  return blank;
}

/** What says which file `data` is, whatever its fuses are and whoever signed it. */
const plainHashOf = (data: Buffer) =>
  hashOf(withoutFuses(isMacProgram(data) ? unsigned(data) : data));

/** Tells the files that are Electron's own, byte for byte but for the fuses and the signature, from ours. */
function electronsOwn(): (file: string, data: Buffer) => boolean {
  const files = filesAt(ELECTRON).filter((file) => lstatSync(file).isFile());
  const known = new Set(files.map((file) => plainHashOf(readFileSync(file))));
  return (_file, data) => known.has(plainHashOf(data));
}

/** The switch that takes Chromium's sandbox away. Electron's own program knows it, and nothing of ours. */
const UNSAFE = "no-sandbox";

/** Each file in `folder` that isn't Electron's and names the switch, or that root lends its rights. */
export function sandboxFailures(
  folder: string,
  isElectrons: (file: string, data: Buffer) => boolean,
): string[] {
  return filesAt(folder)
    .filter((file) => lstatSync(file).isFile())
    .flatMap((file) => {
      const data = readFileSync(file);
      return [
        ...(data.includes(UNSAFE) && !isElectrons(file, data) ? [`${file} names ${UNSAFE}`] : []),
        ...((lstatSync(file).mode & 0o6000) === 0 ? [] : [`${file} runs with its owner's rights`]),
      ];
    });
}

/**
 * What is wrong with the app that has its fuses in `program` and the rest in the folder `resources`,
 * however it was packed. `carried` holds Bazhen's programs as they were built.
 */
async function appFailures(program: string, resources: string, carried: string): Promise<string[]> {
  const bazhen = join(resources, "bazhen");
  const by = readFileSync(join(bazhen, "install.json"), "utf8");
  return [
    ...(await fuseFailures(program)),
    ...archiveFailures(join(resources, "app.asar")),
    ...(isWhole(bazhen) && readdirSync(bazhen).length === FILES.length
      ? []
      : [`${bazhen} isn't ${FILES.join(", ")}`]),
    ...FILES.flatMap((name) => sameFile(join(bazhen, name), join(carried, name))),
    ...(JSON.parse(by).by === "archive" ? [] : [`${bazhen} says it is installed by ${by}`]),
    ...["default_app.asar", "app"]
      .filter((name) => readdirSync(resources).includes(name))
      .map((name) => `${resources} holds ${name}`),
  ];
}

const sameFile = (one: string, other: string) =>
  readFileSync(one).equals(readFileSync(other)) ? [] : [`${one} isn't ${other}`];

const has = (file: string, line: string) =>
  readFileSync(file, "utf8").split("\n").includes(line) ? [] : [`${file} has no line ${line}`];

const the = (folder: string, end: string): string => {
  const [file, ...more] = readdirSync(folder).filter((name) => name.endsWith(end));
  if (file === undefined || more.length > 0) throw new Error(`${folder} has to hold one ${end}`);
  return join(folder, file);
};

/** Those `lines` of a .deb's contents whose file isn't root's alone to change. */
export const ownerFailures = (lines: readonly string[]): string[] =>
  // A link's own rights say nothing.
  lines.filter((line) => !/^(?:l\S+|.{5}-..-\S*) (?:root\/root|0\/0) /.test(line));

/** What is wrong with the files for Linux in `folder`; they are unpacked in the new folder `work`. */
export async function linuxFailures(
  folder: string,
  work: string,
  version: string,
  carried: string,
): Promise<string[]> {
  rmSync(work, { recursive: true, force: true });
  mkdirSync(work, { recursive: true });
  const deb = the(folder, ".deb");
  const image = the(folder, ".AppImage");
  const runIn = (program: string, ...args: string[]) =>
    execFileSync(program, args, {
      cwd: work,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "inherit"],
    });
  const debs = join(work, "deb");
  runIn("dpkg-deb", "--raw-extract", deb, debs);
  const listed = runIn("dpkg-deb", "--contents", deb).split("\n").filter(Boolean);
  const says = runIn("dpkg-deb", "--show", "--showformat", "${Version}", deb);
  // The runtime unpacks the file: nothing in it is started.
  runIn(image, "--appimage-extract");
  const images = join(work, "squashfs-root");

  const isElectrons = electronsOwn();
  const builder = thisBuilder();
  const packed = [debs, images];
  const onLinux = (app: string) => appFailures(join(app, PROGRAM), join(app, "resources"), carried);
  return [
    ...(await onLinux(join(debs, "opt/Bazhen"))),
    ...(await onLinux(images)),
    ...packed.flatMap((one) => sandboxFailures(one, isElectrons)),
    ...packed.flatMap((one) => traceFailures(one, builder, isElectrons)),
    ...ownerFailures(listed).map((line) => `${deb} has a file that others may change: ${line}`),
    ...(says === debVersion(version) ? [] : [`${deb} says it is ${says}`]),
    ...sameFile(join(debs, "DEBIAN/postinst"), at("apps/electron/pack/after-install.sh")),
    ...sameFile(join(debs, "DEBIAN/postrm"), at("apps/electron/pack/after-remove.sh")),
    ...["preinst", "prerm", "triggers"]
      .filter((name) => readdirSync(join(debs, "DEBIAN")).includes(name))
      .map((name) => `${deb} has a ${name}`),
    ...sameFile(
      join(debs, "opt/Bazhen/resources/apparmor-profile"),
      at("apps/electron/pack/apparmor-profile"),
    ),
    ...has(
      join(debs, `usr/share/applications/${APP_ID}.desktop`),
      `Exec=/opt/Bazhen/${PROGRAM} %U`,
    ),
    ...has(join(debs, `usr/share/applications/${APP_ID}.desktop`), `StartupWMClass=${APP_ID}`),
    ...sameFile(join(images, "AppRun"), at("apps/electron/pack/app-run.sh")),
    ...(readFileSync(join(images, `${APP_ID}.desktop`), "utf8") === launcherEntry("AppRun")
      ? []
      : [`${image} has another launcher entry`]),
  ];
}

/** All that is in `folder`: each file by what it holds and who may run it, each link by where it leads. */
const contentsOf = (folder: string): Map<string, string> =>
  new Map(
    filesAt(folder).map((file) => {
      const { mode } = lstatSync(file);
      const is = lstatSync(file).isSymbolicLink()
        ? `leads to ${readlinkSync(file)}`
        : `${(mode & 0o777).toString(8)} ${hashOf(readFileSync(file))}`;
      return [relative(folder, file), is];
    }),
  );

/** The files that aren't the same in the folders `one` and `other`, or are in only one of them. */
export function differences(one: string, other: string): string[] {
  const [ones, others] = [contentsOf(one), contentsOf(other)];
  return [...new Set([...ones.keys(), ...others.keys()])]
    .filter((path) => ones.get(path) !== others.get(path))
    .toSorted()
    .map((path) => `${path} isn't the same in ${one} and ${other}`);
}

/** Each program in `app` that asks for a newer macOS than the app does. */
function systemFailures(app: string): string[] {
  const [major = 0, minor = 0] = MAC.split(".").map(Number);
  return filesAt(app)
    .filter((file) => lstatSync(file).isFile())
    .flatMap((file) => {
      const data = readFileSync(file);
      if (!isMacProgram(data)) return [];
      const [needs, point] = systemOf(data) ?? [Infinity, 0];
      const isNewer = needs > major || (needs === major && point > minor);
      return isNewer ? [`${file} needs macOS ${needs}.${point}, not ${MAC}`] : [];
    });
}

const run = (program: string, ...args: string[]) =>
  execFileSync(program, args, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });

/** What is wrong with the files for a Mac in `folder`; they are unpacked in the new folder `work`. */
export async function macFailures(
  folder: string,
  work: string,
  version: string,
  carried: string,
): Promise<string[]> {
  rmSync(work, { recursive: true, force: true });
  mkdirSync(work, { recursive: true });
  const zipped = join(work, "zip");
  run("ditto", "-x", "-k", the(folder, ".zip"), zipped);
  const mount = join(work, "dmg");
  mkdirSync(mount);
  run("hdiutil", "attach", the(folder, ".dmg"), "-readonly", "-nobrowse", "-mountpoint", mount);
  try {
    const app = join(mount, "Bazhen.app");
    const says = (key: string) =>
      run("plutil", "-extract", key, "raw", join(app, "Contents/Info.plist")).trim();
    const due = {
      CFBundleIdentifier: APP_ID,
      CFBundleShortVersionString: version,
      LSMinimumSystemVersion: MAC,
    };
    // It throws where the signature doesn't hold, and has said why.
    for (const one of [app, join(zipped, "Bazhen.app")]) {
      run("codesign", "--verify", "--deep", "--strict", one);
    }
    const isElectrons = electronsOwn();
    return [
      ...differences(app, join(zipped, "Bazhen.app")),
      ...readdirSync(zipped)
        .filter((name) => name !== "Bazhen.app")
        .map((name) => `the .zip holds ${name}`),
      ...(readlinkSync(join(mount, "Applications")) === "/Applications"
        ? []
        : ["the .dmg's link leads elsewhere"]),
      ...(await appFailures(app, join(app, "Contents/Resources"), carried)),
      ...systemFailures(app),
      ...sandboxFailures(mount, isElectrons),
      ...traceFailures(mount, thisBuilder(), isElectrons),
      ...Object.entries(due)
        .filter(([key, value]) => says(key) !== value)
        .map(([key, value]) => `the app's ${key} is ${says(key)}, not ${value}`),
    ];
  } finally {
    run("hdiutil", "detach", mount);
  }
}
