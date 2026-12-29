//! What Waxwing knows of each model: its limits, its prices, and the context
//! size at which a session on it compacts.
//!
//! The figures are Waxwing's own, not the loop library's catalog: the library
//! is pinned, and a model released after the pin (Sonnet 5.6, after alpha.16)
//! isn't in its catalog. A model not listed here still runs, with
//! [`ModelInfo::fallback`]'s figures and no prices.

/// Prices in US dollars per million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prices {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    /// A five-minute cache write, the kind the provider asks for.
    pub cache_write: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    /// The API's model ID.
    pub id: String,
    pub context: u64,
    pub max_output: u64,
    pub prices: Option<Prices>,
    /// Prices for a request whose prompt is longer than `.0` tokens, cache
    /// reads and writes counted.
    pub long_prices: Option<(u64, Prices)>,
    /// The context size, in tokens, at which a session compacts unless its
    /// config says otherwise.
    pub compact_at: u64,
}

/// The model a session uses when nothing says which, with an Anthropic key:
/// the current Sonnet (decision 22).
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-6";

/// Where a model with no default of its own compacts.
pub const FALLBACK_COMPACT_AT: u64 = 100_000;

impl ModelInfo {
    /// What's known of `id`, or the fallback's figures.
    pub fn of(id: &str) -> ModelInfo {
        known(id).unwrap_or_else(|| ModelInfo::fallback(id))
    }

    /// Figures for a model Waxwing doesn't list: the 200K context every
    /// current Claude model has at least, the output limit the provider takes
    /// for granted, and no prices.
    pub fn fallback(id: &str) -> ModelInfo {
        ModelInfo {
            id: id.to_string(),
            context: 200_000,
            max_output: 32_000,
            prices: None,
            long_prices: None,
            compact_at: FALLBACK_COMPACT_AT,
        }
    }

    /// What a request cost, from its tokens. `input` is the whole prompt,
    /// cache reads and writes included, as the provider reports it.
    pub fn cost(&self, input: u64, output: u64, cache_read: u64, cache_write: u64) -> Option<f64> {
        let prices = match self.long_prices {
            Some((above, long)) if input > above => long,
            _ => self.prices?,
        };
        let fresh = input.saturating_sub(cache_read + cache_write) as f64;
        Some(
            (fresh * prices.input
                + output as f64 * prices.output
                + cache_read as f64 * prices.cache_read
                + cache_write as f64 * prices.cache_write)
                / 1e6,
        )
    }
}

/// The models Waxwing has figures for, from Anthropic's model and pricing
/// pages as read on 2026-12-29.
fn known(id: &str) -> Option<ModelInfo> {
    let m = |context, max_output, prices, long_prices, compact_at| ModelInfo {
        id: id.to_string(),
        context,
        max_output,
        prices: Some(prices),
        long_prices,
        compact_at,
    };
    Some(match id {
        // Haiku 5.5 costs five times as much per token past 100K tokens of
        // prompt, so it compacts at 80K, below that.
        "claude-haiku-5-5" => m(
            1_000_000,
            128_000,
            Prices {
                input: 0.10,
                output: 0.50,
                cache_read: 0.01,
                cache_write: 0.125,
            },
            Some((
                100_000,
                Prices {
                    input: 0.50,
                    output: 2.50,
                    cache_read: 0.05,
                    cache_write: 0.625,
                },
            )),
            80_000,
        ),
        // Sonnet 5.6 has one price for its whole 1M window. Every request
        // sends the whole context again, so the point is set by cost and by
        // how well the model keeps track of a long context, not by a price
        // step: 200K.
        "claude-sonnet-5-6" => m(
            1_000_000,
            128_000,
            Prices {
                input: 2.0,
                output: 10.0,
                cache_read: 0.10,
                cache_write: 2.50,
            },
            None,
            200_000,
        ),
        "claude-sonnet-5-5" => m(
            1_000_000,
            128_000,
            Prices {
                input: 2.0,
                output: 10.0,
                cache_read: 0.10,
                cache_write: 2.50,
            },
            None,
            200_000,
        ),
        "claude-opus-5-5" => m(
            1_000_000,
            128_000,
            Prices {
                input: 4.0,
                output: 20.0,
                cache_read: 0.20,
                cache_write: 5.0,
            },
            None,
            200_000,
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haiku_prices_past_100k_are_higher() {
        let haiku = ModelInfo::of("claude-haiku-5-5");
        let short = haiku.cost(10_000, 0, 0, 0).unwrap();
        assert!((short - 0.001).abs() < 1e-12, "{short}");
        let below = haiku.cost(100_000, 0, 0, 0).unwrap();
        let above = haiku.cost(100_001, 0, 0, 0).unwrap();
        assert!(above > below * 4.9, "{below} {above}");
        // The spike's first shop request: 1,464 in, 1,460 of them written to the cache.
        let first = haiku.cost(1_464, 0, 0, 1_460).unwrap();
        assert!((first - (4.0 * 0.10 + 1_460.0 * 0.125) / 1e6).abs() < 1e-12);
    }

    #[test]
    fn an_unknown_model_runs_without_prices() {
        let m = ModelInfo::of("claude-something-new");
        assert_eq!(m.compact_at, FALLBACK_COMPACT_AT);
        assert_eq!(m.cost(10, 10, 0, 0), None);
        assert_eq!(ModelInfo::of(DEFAULT_MODEL).compact_at, 200_000);
    }
}
