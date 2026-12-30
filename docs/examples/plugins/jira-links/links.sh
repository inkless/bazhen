#!/bin/sh
# Labels each link to a Jira ticket with the ticket's status, for a plugin (bazhen docs plugins). Needs
# curl and jq. A link to anything else gets no answer, so it stays as it is.

# Put your site's address here, and in plugin.toml. The key goes to it alone, wherever a link leads.
site=https://example.atlassian.net
# Your key is in this file, which you make yourself: an empty one first, then chmod 600, so that only
# you can read it, then one line in it: user = "you@example.com:your-api-token"
# The email is the one you sign in to Jira with. The token is an API token without scopes, which you
# make in your Atlassian account, under Security. It ends after a year at most. Never put it in a file
# of the plugin.
key=$HOME/.config/jira-links

fail() {
  printf 'jira-links: %s\n' "$1" >&2
  exit 1
}

for tool in curl jq; do
  command -v "$tool" >/dev/null || fail "$tool isn't installed, and this script needs it."
done

site=${site%/}
# With the address this file comes with, your key would go to somebody else's site.
case $site in
  https://example.*) fail "put your Jira site's address in links.sh, after site=, and in plugin.toml." ;;
esac

links=$(jq -cs --arg at "$site/browse/" '[.[] | select(.address | startswith($at))
  | (.address | ltrimstr($at) | sub("[?#].*"; "") | ascii_upcase) as $key
  | select($key | test("^[A-Z][A-Z0-9_]*-[0-9]+$"))
  | {id, name, key: $key}]') || fail "the links it was given can't be read."

# What is wrong with the file is said without a word of what is in it.
line='user = "you@example.com:your-api-token"'
[ -e "$key" ] ||
  fail "there is no $key. Make an empty one, run chmod 600 $key, then write one line in it: $line"
# The mode as ls shows it. After it may come a mark: + for an access list, by which others may read
# the file whatever its mode. A Mac shows one mark alone, so there a list can also stand behind an @,
# which this lets pass.
case $(ls -ldL "$key") in
  -r[w-]-------+*) fail "$key has an access list, so others may read it. Make the file anew." ;;
  -r[w-]-------*) ;;
  *) fail "$key must be a file only you can read. Run: chmod 600 $key" ;;
esac
# Nothing else, as curl would do what another line says, such as follow a redirect with the key.
is_line='^user = "[^":\\]+:[^"\\]+"$'
if ! grep -Eq "$is_line" "$key" || grep -Eqv "$is_line" "$key"; then
  fail "what is in $key must be one line, with nothing after it: $line"
fi

[ "$links" != "[]" ] || exit 0

# --disable comes first: it leaves out ~/.curlrc.
answer=$(printf '%s\n' "$links" |
  jq -c '{issueIdsOrKeys: (map(.key) | unique), fields: ["status"]}' |
  curl --disable --silent --show-error --fail --proto =https --max-time 20 --config "$key" \
    --header 'Content-Type: application/json' --data @- "$site/rest/api/3/issue/bulkfetch") ||
  fail "Jira gave no answer. If the error is 401, your token is wrong or has ended: put a new one in $key"

# Any status goes by its own name, as one line of at most 40 characters. Its colour is that of its
# category. Atlassian's published description doesn't list the categories' keys, so these three may
# not be all: one that isn't here is grey.
printf '%s\n%s\n' "$links" "$answer" | jq -cs '
  {"new": "neutral", "indeterminate": "accent", "done": "positive"} as $tones
  | if length == 2 then . else error("it is not one answer") end
  | .[0] as $links
  | (.[1].issues | if type == "array" then . else error("it has no issues") end
    | map({(.key): .fields.status}) | add // {}) as $said
  | $links[]
  | $said[.key] as $status
  | ($status.name // "" | gsub("[\\p{Cc}\\p{Cf}\\p{Z}\\x{e0000}-\\x{e007f}]+"; " ")
    | sub("^ "; "") | .[:40]) as $text
  | select($text != "")
  | {id, name: (.name // .key),
      labels: [{$text, tone: ($tones[$status.statusCategory.key // ""] // "neutral")}]}' ||
  fail "Jira's answer can't be read."
