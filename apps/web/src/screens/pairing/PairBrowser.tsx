import { useAppViewport } from "../../shell/app-viewport.ts";
import { PairForm } from "./PairForm.tsx";
import "./pairing.css";

/**
 * The whole page of a browser the daemon refuses until it is paired. The app draws its shell again
 * once it is paired.
 */
export function PairBrowser() {
  useAppViewport();
  return (
    <main className="pairing">
      <PairForm title="h1" />
    </main>
  );
}
