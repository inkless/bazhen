import { useHost } from "../../host/hooks.ts";
import { useAppViewport } from "../../shell/app-viewport.ts";
import { Mark } from "../../shell/Mark.tsx";
import { useAsksForCode } from "../../subjects/pairing.ts";
import { PairForm } from "./PairForm.tsx";
import "./pairing.css";

/**
 * The whole page of a browser the daemon refuses until it is paired, with only the mark while the
 * desktop app may still pair it. The app draws its shell again once it is paired.
 */
export function PairBrowser() {
  useAppViewport();
  const asks = useAsksForCode(useHost().platform.host === "desktop");
  return (
    <main className="pairing">
      <div className="mark-page">
        <Mark />
        {asks && <PairForm title="h1" />}
      </div>
    </main>
  );
}
