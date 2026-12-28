import { Button } from "@bazhen/web-ui/Button.tsx";
import { useHost } from "../../host/hooks.ts";
import "./other-computers.css";

/** Where the desktop app adds the first of the person's other computers; its strip then does. */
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
      <Button onPress={() => host.addComputer()}>Add a computer</Button>
    </section>
  );
}
