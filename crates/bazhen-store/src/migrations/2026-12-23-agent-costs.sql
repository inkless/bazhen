-- What each agent spent on each of the machine's local days with each model: estimated dollars, in
-- millionths, or tokens, as its harness reports, the other NULL. Input tokens count the cached
-- ones; whether they count those written to the cache isn't known. `model` is '' where it isn't
-- known. A row names its agent and outlives it.
CREATE TABLE agent_costs (
  agent_id TEXT NOT NULL,
  agent_name TEXT,
  harness TEXT NOT NULL,
  day TEXT NOT NULL,
  model TEXT NOT NULL,
  usd_micros INTEGER,
  input_tokens INTEGER,
  cached_input_tokens INTEGER,
  cache_write_input_tokens INTEGER,
  output_tokens INTEGER,
  PRIMARY KEY (agent_id, day, model)
) STRICT;
-- The running total each harness session last reported, which its next is counted from, and the
-- highest it ever did. `terminal_id` and `generation` are the process that reported it. `fell` is
-- 1 from when a new process reports a lower total until the total next rises.
CREATE TABLE session_totals (
  harness TEXT NOT NULL,
  session TEXT NOT NULL,
  terminal_id TEXT NOT NULL,
  generation INTEGER NOT NULL,
  fell INTEGER NOT NULL,
  usd_micros INTEGER NOT NULL,
  input_tokens INTEGER NOT NULL,
  cached_input_tokens INTEGER NOT NULL,
  cache_write_input_tokens INTEGER NOT NULL,
  output_tokens INTEGER NOT NULL,
  highest_usd_micros INTEGER NOT NULL,
  highest_input_tokens INTEGER NOT NULL,
  highest_cached_input_tokens INTEGER NOT NULL,
  highest_cache_write_input_tokens INTEGER NOT NULL,
  highest_output_tokens INTEGER NOT NULL,
  PRIMARY KEY (harness, session)
) STRICT;
