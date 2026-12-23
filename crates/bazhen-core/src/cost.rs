//! What a harness says its session has spent.

/// An amount spent: dollars from a harness that estimates them, tokens from one that counts them,
/// and zero in what it doesn't say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spend {
    /// Millionths of a US dollar.
    pub usd_micros: u64,
    /// Input tokens, the cached ones among them.
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    /// Input tokens written to the cache. Whether `input_tokens` counts them too isn't known: the
    /// harness that reports them doesn't say.
    pub cache_write_input_tokens: u64,
    pub output_tokens: u64,
}

/// A harness's running total for one of its sessions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spent {
    /// The model in use, where the report names it.
    pub model: Option<String>,
    pub total: Spend,
    /// How much of `total` is known to be new when the session has no total on record; the rest
    /// may have been spent before, or by the session it was copied from.
    pub fresh: Spend,
}
