import "@bazhen/web-ui/tokens.generated.css";
import "@bazhen/web-ui/ui.css";
import "./shell.css";

/**
 * The frame every screen shows in: the rail, the centre and Details, each a landmark of its own.
 * What fills them, and which show at each size, the shell decides (docs/app-architecture.md §7).
 */
export function Shell() {
  return (
    <div className="bz-shell">
      <nav className="bz-shell-rail" aria-label="Rail" />
      <main className="bz-shell-centre" />
      <aside className="bz-shell-details" aria-label="Details" />
    </div>
  );
}
