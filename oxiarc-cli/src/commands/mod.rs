//! Command implementations for OxiArc CLI.

use clap::ValueEnum;

pub mod add;
pub mod cat;
pub mod convert;
pub mod create;
pub mod detect;
pub mod exec;
pub mod extract;
pub mod info;
pub mod list;
pub mod man;
pub mod put;
pub mod test;

/// Sort order for list command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum SortBy {
    /// Sort by name (alphabetical)
    #[default]
    Name,
    /// Sort by file size
    Size,
    /// Sort by modification date
    Date,
    /// Sort by compression ratio (compressed_size / original_size)
    Ratio,
    /// Keep the order of the archive
    None,
}
