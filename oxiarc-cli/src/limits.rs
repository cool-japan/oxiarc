//! `--limit` and `--strict-limits`: how much an archive may make us do.
//!
//! The names follow `fop --limit`. Every limit applies to what is actually
//! decoded, never just to what an archive declares.

use crate::error::{CliError, CliResult};
use crate::utils::parse_byte_size;
use std::str::FromStr;

/// Below this much output the `ratio` limit does not apply: small inputs
/// reach extreme ratios harmlessly.
const RATIO_FLOOR: u64 = 1024 * 1024;

/// Nesting level of the archive this process works on, set by `exec` for the
/// commands it starts.
pub const DEPTH_ENV: &str = "OXIARC_DEPTH";
/// The `depth` limit handed down by `exec` in the same way.
pub const DEPTH_LIMIT_ENV: &str = "OXIARC_LIMIT_DEPTH";

/// What `--strict-limits` stands for. These are estimates of what an
/// ordinary document needs with ample room, not measured thresholds.
const STRICT: Limits = Limits {
    entries: Some(10_000),
    entry_bytes: Some(256 * 1024 * 1024),
    total_bytes: Some(1024 * 1024 * 1024),
    ratio: Some(200),
    depth: Some(3),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LimitName {
    Entries,
    EntryBytes,
    TotalBytes,
    Ratio,
    Depth,
}

/// One `--limit NAME=NUMBER` argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitArg {
    name: LimitName,
    value: Option<u64>,
}

impl FromStr for LimitArg {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (name, value) = text
            .split_once('=')
            .ok_or_else(|| format!("expected NAME=NUMBER, got '{text}'"))?;
        let name = match name.trim() {
            "entries" => LimitName::Entries,
            "entry-bytes" => LimitName::EntryBytes,
            "total-bytes" => LimitName::TotalBytes,
            "ratio" => LimitName::Ratio,
            "depth" => LimitName::Depth,
            other => {
                return Err(format!(
                    "unknown limit '{other}' (known: entries, entry-bytes, total-bytes, ratio, depth)"
                ));
            }
        };
        let value = match value.trim() {
            "none" => None,
            number if matches!(name, LimitName::EntryBytes | LimitName::TotalBytes) => {
                Some(parse_byte_size(number)?)
            }
            number => Some(
                number
                    .parse()
                    .map_err(|_| format!("invalid number: '{number}'"))?,
            ),
        };
        Ok(Self { name, value })
    }
}

/// The limits in force; `None` means unlimited.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    entries: Option<u64>,
    entry_bytes: Option<u64>,
    total_bytes: Option<u64>,
    ratio: Option<u64>,
    depth: Option<u64>,
}

/// The command-line options shared by every command that reads archives.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct LimitArgs {
    /// Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested
    /// archives). Repeatable; "none" removes a limit set by --strict-limits.
    /// Byte limits accept a k, M or G suffix
    #[arg(long = "limit", value_name = "NAME=NUMBER")]
    pub limit: Vec<LimitArg>,

    /// Use a set of limits meant for files from an unknown source
    #[arg(long)]
    pub strict_limits: bool,

    /// Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G);
    /// same as --limit entry-bytes=SIZE
    #[arg(long, value_name = "SIZE", value_parser = parse_byte_size)]
    pub memory_limit: Option<u64>,
}

impl LimitArgs {
    /// Combine the options; an individual `--limit` beats `--strict-limits`
    /// and `--memory-limit`.
    pub fn resolve(&self) -> Limits {
        let mut limits = if self.strict_limits {
            STRICT
        } else {
            Limits::default()
        };
        if self.memory_limit.is_some() {
            limits.entry_bytes = self.memory_limit;
        }
        limits.depth = match (limits.depth, env_number(DEPTH_LIMIT_ENV)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        for arg in &self.limit {
            let slot = match arg.name {
                LimitName::Entries => &mut limits.entries,
                LimitName::EntryBytes => &mut limits.entry_bytes,
                LimitName::TotalBytes => &mut limits.total_bytes,
                LimitName::Ratio => &mut limits.ratio,
                LimitName::Depth => &mut limits.depth,
            };
            *slot = arg.value;
        }
        limits
    }
}

fn env_number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// Nesting level of an archive opened by this process, starting at 1.
pub fn current_depth() -> u64 {
    env_number(DEPTH_ENV).unwrap_or(0).saturating_add(1)
}

impl Limits {
    pub fn entry_bytes(&self) -> Option<u64> {
        self.entry_bytes
    }

    pub fn depth(&self) -> Option<u64> {
        self.depth
    }

    pub fn check_depth(&self) -> CliResult<()> {
        let depth = current_depth();
        match self.depth {
            Some(limit) if depth > limit => Err(CliError::limit(format!(
                "this archive is nested {depth} deep, which exceeds --limit depth={limit}"
            ))),
            _ => Ok(()),
        }
    }

    pub fn check_entries(&self, count: usize) -> CliResult<()> {
        match self.entries {
            Some(limit) if count as u64 > limit => Err(CliError::limit(format!(
                "the archive has {count} entries, which exceeds --limit entries={limit}"
            ))),
            _ => Ok(()),
        }
    }

    /// The error for an entry that is larger than `--limit entry-bytes`.
    pub fn entry_too_large(name: &str, limit: u64) -> CliError {
        CliError::limit(format!(
            "'{name}' exceeds --limit entry-bytes={limit} (--memory-limit)"
        ))
    }
}

/// How much may be decoded next, and which limit says so.
#[derive(Debug, Clone, Copy)]
pub struct Allowance {
    bytes: Option<u64>,
    reason: Reason,
}

#[derive(Debug, Clone, Copy)]
enum Reason {
    Entry(u64),
    Total(u64),
    Ratio(u64),
}

impl Allowance {
    /// Largest acceptable size; `None` when unlimited.
    pub fn bytes(&self) -> Option<u64> {
        self.bytes
    }

    /// Tighten to `bytes`, on behalf of the per-entry limit `limit`.
    pub fn capped(self, bytes: u64, limit: u64) -> Self {
        if self.permits(bytes) && self.bytes != Some(bytes) {
            Self {
                bytes: Some(bytes),
                reason: Reason::Entry(limit),
            }
        } else {
            self
        }
    }

    pub fn permits(&self, size: u64) -> bool {
        self.bytes.is_none_or(|limit| size <= limit)
    }

    /// The error for an entry that needs more than the allowance.
    pub fn error(&self, name: &str) -> CliError {
        match self.reason {
            Reason::Entry(limit) => Limits::entry_too_large(name, limit),
            Reason::Total(limit) => CliError::limit(format!(
                "unpacking '{name}' exceeds --limit total-bytes={limit}"
            )),
            Reason::Ratio(limit) => CliError::limit(format!(
                "'{name}' unpacks to more than {limit} times its size, which exceeds --limit ratio={limit}"
            )),
        }
    }

    pub fn check(&self, name: &str, size: u64) -> CliResult<()> {
        if self.permits(size) {
            Ok(())
        } else {
            Err(self.error(name))
        }
    }
}

/// Running account of what has been decoded.
#[derive(Debug, Clone)]
pub struct Budget {
    limits: Limits,
    used: u64,
}

impl Budget {
    pub fn new(limits: Limits) -> Self {
        Self { limits, used: 0 }
    }

    /// The allowance for an entry of `compressed` stored bytes.
    pub fn entry(&self, compressed: u64) -> Allowance {
        self.allowance(self.limits.entry_bytes, compressed)
    }

    /// The allowance for the TAR inside a compressed TAR, which holds many
    /// entries and is therefore exempt from the per-entry limit.
    pub fn container(&self, compressed: u64) -> Allowance {
        self.allowance(None, compressed)
    }

    fn allowance(&self, entry: Option<u64>, compressed: u64) -> Allowance {
        let candidates = [
            entry.map(|limit| (limit, Reason::Entry(limit))),
            self.limits
                .total_bytes
                .map(|limit| (limit.saturating_sub(self.used), Reason::Total(limit))),
            self.limits.ratio.map(|limit| {
                (
                    compressed.saturating_mul(limit).max(RATIO_FLOOR),
                    Reason::Ratio(limit),
                )
            }),
        ];
        match candidates.into_iter().flatten().min_by_key(|(b, _)| *b) {
            Some((bytes, reason)) => Allowance {
                bytes: Some(bytes),
                reason,
            },
            None => Allowance {
                bytes: None,
                reason: Reason::Entry(u64::MAX),
            },
        }
    }

    pub fn charge(&mut self, size: u64) {
        self.used = self.used.saturating_add(size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(strict: bool, limits: &[&str]) -> LimitArgs {
        LimitArgs {
            limit: limits
                .iter()
                .map(|l| l.parse().expect("valid limit"))
                .collect(),
            strict_limits: strict,
            memory_limit: None,
        }
    }

    #[test]
    fn single_limits_override_the_strict_set() {
        let limits = args(true, &["entries=5", "ratio=none"]).resolve();
        assert_eq!(limits.entries, Some(5));
        assert_eq!(limits.ratio, None);
        assert_eq!(limits.total_bytes, STRICT.total_bytes);
        assert!(limits.check_entries(5).is_ok());
        assert!(limits.check_entries(6).is_err());
    }

    #[test]
    fn malformed_limits_are_rejected() {
        for bad in [
            "entries",
            "bogus=1",
            "ratio=x",
            "entries=1k",
            "entry-bytes=-1",
        ] {
            assert!(bad.parse::<LimitArg>().is_err(), "{bad}");
        }
        assert_eq!(
            "entry-bytes=2k".parse::<LimitArg>().map(|l| l.value),
            Ok(Some(2_000))
        );
    }

    #[test]
    fn the_tightest_limit_decides_and_totals_accumulate() {
        let mut budget = Budget::new(args(false, &["entry-bytes=10", "total-bytes=15"]).resolve());
        assert_eq!(budget.entry(1).bytes(), Some(10));
        budget.charge(10);
        let left = budget.entry(1);
        assert_eq!(left.bytes(), Some(5));
        assert!(left.error("x").to_string().contains("total-bytes=15"));
    }

    #[test]
    fn ratio_ignores_small_output() {
        let budget = Budget::new(args(false, &["ratio=10"]).resolve());
        assert!(budget.entry(1).permits(RATIO_FLOOR));
        assert!(!budget.entry(1).permits(RATIO_FLOOR + 1));
        assert!(budget.entry(1 << 20).permits(10 << 20));
    }
}
