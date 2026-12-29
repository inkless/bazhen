// What `make desktop-files` looks at in the finished files, each unpacked again as a person's computer
// would: none is right because the settings it was made by are.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { lstatSync, mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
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

const at = (path: string) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const ELECTRON = at("apps/electron/node_modules/electron/dist");
const PROGRAM = "bazhen-desktop";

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

/** Tells the files that are Electron's own, byte for byte but for the fuses, from ours. */
function electronsOwn(): (file: string, data: Buffer) => boolean {
  const known = new Set(filesAt(ELECTRON).map((file) => hashOf(withoutFuses(readFileSync(file)))));
  return (_file, data) => known.has(hashOf(withoutFuses(data)));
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

/** What is wrong with the app in the folder `app`, however it was packed. */
async function appFailures(app: string): Promise<string[]> {
  const resources = join(app, "resources");
  const bazhen = join(resources, "bazhen");
  const by = readFileSync(join(bazhen, "install.json"), "utf8");
  return [
    ...(await fuseFailures(join(app, PROGRAM))),
    ...archiveFailures(join(resources, "app.asar")),
    ...(isWhole(bazhen) && readdirSync(bazhen).length === FILES.length
      ? []
      : [`${bazhen} isn't ${FILES.join(", ")}`]),
    ...(JSON.parse(by).by === "app" ? [] : [`${bazhen} says it is installed by ${by}`]),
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
): Promise<string[]> {
  rmSync(work, { recursive: true, force: true });
  mkdirSync(work, { recursive: true });
  const deb = the(folder, ".deb");
  const image = the(folder, ".AppImage");
  const run = (program: string, ...args: string[]) =>
    execFileSync(program, args, {
      cwd: work,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "inherit"],
    });
  const debs = join(work, "deb");
  run("dpkg-deb", "--raw-extract", deb, debs);
  const listed = run("dpkg-deb", "--contents", deb).split("\n").filter(Boolean);
  const says = run("dpkg-deb", "--show", "--showformat", "${Version}", deb);
  // The runtime unpacks the file: nothing in it is started.
  run(image, "--appimage-extract");
  const images = join(work, "squashfs-root");

  const isElectrons = electronsOwn();
  const builder = thisBuilder();
  const packed = [debs, images];
  return [
    ...(await appFailures(join(debs, "opt/Bazhen"))),
    ...(await appFailures(images)),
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
