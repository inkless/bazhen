//! What a plugin can do: the parts it may have, the core's and those a layer brings.

/// One thing a plugin can do, which its `plugin.toml` has as the table `name`. The program each part
/// runs and its time limit are the core's to read.
#[derive(Debug, Clone, Copy)]
pub struct PluginPart {
    pub name: &'static str,
    /// The keys its table takes beside `run` and `time_limit_seconds`.
    pub keys: &'static [&'static str],
    /// Checks the values of `keys` in its table, and says why one can't be used.
    pub check: fn(&toml::Table) -> Result<(), String>,
    /// Whether the tables of two plugins, each one that `check` takes, can both want the same thing,
    /// which then goes to the first by name alone.
    pub both_want: fn(&toml::Table, &toml::Table) -> bool,
}

/// The part that passes on what needs the human.
pub const ALERTS: PluginPart = PluginPart {
    name: "alerts",
    keys: &[],
    check: |_| Ok(()),
    both_want: |_, _| true,
};
