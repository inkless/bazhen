import { Button } from "@bazhen/web-ui/Button.tsx";
import { useHost } from "../../host/hooks.ts";
import "./other-computers.css";

/** The ways to the desktop app's own pages, to add another computer of the person's and to manage them. */
export function OtherComputers() {
  const host = useHost();
  if (!host.capabilities.has("addComputer")) return null;
  return (
    <section className="other-computers" aria-labelledby="other-computers-heading">
      <h2 id="other-computers-heading">Other computers</h2>
      <p>
        This app can also show the Bazhen of another computer of yours, over your own{" "}
        <code>ssh</code>. Bazhen must be installed there. A strip at the left then switches between
        them. Messages to other computers are set up apart, in config.toml.
      </p>
      <div className="settings-actions">
        <Button onPress={() => host.addComputer()}>Add a computer</Button>
        {host.capabilities.has("manageComputers") && (
          <Button onPress={() => host.manageComputers()}>Manage computers</Button>
        )}
      </div>
    </section>
  );
}
