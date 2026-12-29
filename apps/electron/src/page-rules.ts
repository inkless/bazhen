/**
 * What another computer's page may do besides showing itself: run its scripts, keep its settings,
 * send its forms and ask for a link to be opened. Not in here, so it can't: print, and `alert` and
 * its kind, which come up over whichever page is shown. A worker is let in from a blob alone, which
 * the page has made itself: it is held to these rules, and Bazhen's page draws charts in one. It ends
 * with the page, a shared one too, by a switch in `main.ts`. None from an address is let in, as a
 * service worker could answer for the page without these rules.
 */
const CONTENT =
  "sandbox allow-scripts allow-same-origin allow-forms allow-popups " +
  "allow-popups-to-escape-sandbox allow-downloads; worker-src blob:";
/** No video of its own window, which would stay in sight after a switch to another computer. */
const FEATURES = "picture-in-picture=()";

type Headers = Record<string, string[]>;

/** The answer's `headers` with the rules for another computer's page beside the page's own. */
export function withRules(headers: Headers): Headers {
  const ruled: Headers = {};
  const own: string[] = [];
  for (const [name, values] of Object.entries(headers)) {
    const called = name.toLowerCase();
    if (called === "content-security-policy") own.push(...values);
    else if (called !== "permissions-policy") ruled[name] = values;
  }
  // Each policy holds by itself, so the page's own takes nothing from this one.
  return {
    ...ruled,
    "Content-Security-Policy": [...own, CONTENT],
    "Permissions-Policy": [FEATURES],
  };
}
