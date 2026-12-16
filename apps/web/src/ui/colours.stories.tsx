import type { StoryMeta } from "../gallery/gallery.ts";
import { useScheme } from "../gallery/kit.tsx";
import { tokenVar } from "./token-sheet.ts";
import { themeColours } from "./token-values.ts";

export default { title: "Colour tokens" } satisfies StoryMeta;

/**
 * Every semantic colour, from design/tokens/, with the hex it resolves to in the story's scheme.
 * A system preference for more contrast draws its overrides.
 */
export const Semantic = () => {
  const scheme = useScheme();
  return (
    <table aria-label={`${scheme} colours`}>
      <tbody>
        {[...themeColours(scheme, false)].map(([name, colour]) => (
          <tr key={name}>
            <td>
              <span
                style={{
                  display: "inline-block",
                  width: "var(--space-24)",
                  height: "var(--space-16)",
                  border: "var(--stroke-hairline) solid var(--color-border-strong)",
                  background: tokenVar(name),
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
  );
};
