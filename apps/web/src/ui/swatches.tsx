import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import type { Scheme } from "./token-sheet.ts";
import { themeColours } from "./token-values.ts";
import "./tokens.generated.css";
import "./ui.css";

const SCHEMES: Scheme[] = ["light", "dark"];

/** Dev only (`/swatches.html` on the Vite dev server): every semantic colour in both themes. */
function Swatches() {
  return (
    <main style={{ padding: "var(--space-4)" }}>
      <h1>Colour tokens</h1>
      <p>
        {themeColours("light", false).size} semantic tokens, from design/tokens/. A system
        preference for more contrast draws its overrides.
      </p>
      <div style={{ display: "flex", flexWrap: "wrap", gap: "var(--space-4)" }}>
        {SCHEMES.map((scheme) => (
          <table
            key={scheme}
            aria-label={`${scheme} theme`}
            style={{
              colorScheme: scheme,
              background: "var(--color-bg)",
              color: "var(--color-text)",
              padding: "var(--space-3)",
            }}
          >
            <tbody>
              {[...themeColours(scheme, false)].map(([name, colour]) => (
                <tr key={name}>
                  <td>
                    <span
                      style={{
                        display: "inline-block",
                        width: "var(--space-5)",
                        height: "var(--space-4)",
                        border: "1px solid var(--color-border-strong)",
                        background: `var(--${name})`,
                      }}
                    />
                  </td>
                  <td>
                    <code>--{name}</code>
                  </td>
                  <td>
                    <code>{colour.hex}</code>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ))}
      </div>
    </main>
  );
}

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");
createRoot(root).render(
  <StrictMode>
    <Swatches />
  </StrictMode>,
);
