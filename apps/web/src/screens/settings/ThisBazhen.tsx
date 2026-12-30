import { type ThisBazhen as This, useUpdates } from "../../subjects/updates.ts";

/** What is said of each who installs Bazhen. */
const INSTALLED = {
  bazhen: "installed by Bazhen itself",
  homebrew: "installed by Homebrew",
  npm: "installed by npm",
  cargo: "installed by Cargo",
  archive: "unpacked from a download",
} as const satisfies Record<NonNullable<This["by"]>, string>;

function saysOf({ version, by, checkout }: This): string {
  if (checkout) return `Version ${version}, built from a checkout`;
  if (by === undefined) return `Version ${version}. Who installed it isn't known.`;
  return `Version ${version}, ${INSTALLED[by]}`;
}

/** Which Bazhen this page is of, and who put it where it is. Nothing where the daemon can't tell. */
export function ThisBazhen() {
  const updates = useUpdates();
  const here = updates.status === "ready" ? updates.data.this : null;
  if (here === null) return null;
  return (
    <section className="settings-item">
      <h2>This Bazhen</h2>
      <p>{saysOf(here)}</p>
      <p>
        <code>{here.folder}</code>
      </p>
    </section>
  );
}
