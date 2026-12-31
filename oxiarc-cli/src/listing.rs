//! Printing entry lists: plain, verbose and as a tree.

use crate::archive_io::Item;
use crate::commands::SortBy;
use crate::error::CliResult;
use crate::output::{Out, outln};
use crate::style::Styler;
use oxiarc_core::EntryType;
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// An entry together with its position in the archive.
pub type Row<'a> = (usize, &'a Item);

pub fn sort_rows(rows: &mut [Row<'_>], sort_by: SortBy, reverse: bool) {
    let packed_share = |item: &Item| {
        if item.entry.size > 0 {
            item.entry.compressed_size as f64 / item.entry.size as f64
        } else {
            0.0
        }
    };
    match sort_by {
        SortBy::None => {}
        SortBy::Name => rows.sort_by(|a, b| a.1.name().cmp(b.1.name())),
        SortBy::Size => rows.sort_by_key(|(_, item)| item.entry.size),
        SortBy::Date => rows.sort_by_key(|(_, item)| item.entry.modified),
        SortBy::Ratio => rows.sort_by(|a, b| {
            packed_share(a.1)
                .partial_cmp(&packed_share(b.1))
                .unwrap_or(Ordering::Equal)
        }),
    }
    if reverse {
        rows.reverse();
    }
}

fn styled_name(item: &Item, name: &str, styler: &Styler) -> String {
    match item.entry.entry_type {
        EntryType::Directory => styler.dir_entry(name).to_string(),
        EntryType::Symlink => styler.symlink_entry(name).to_string(),
        _ => styler.file_entry(name).to_string(),
    }
}

pub fn print_rows(
    rows: &[Row<'_>],
    verbose: bool,
    out: &mut Out,
    styler: &Styler,
) -> CliResult<()> {
    if !verbose {
        for (_, item) in rows {
            out.line(styled_name(item, item.name(), styler))?;
        }
        return Ok(());
    }

    let header = format!(
        "{:>10} {:>10} {:>6} {:>8}  Name",
        "Size", "Compressed", "Ratio", "Method"
    );
    out.line(styler.header(&header))?;
    out.line("-".repeat(60))?;
    let mut total_size = 0u64;
    let mut total_compressed = 0u64;
    for (_, item) in rows {
        let entry = &item.entry;
        let ratio = if entry.size > 0 {
            format!("{:.1}%", entry.space_savings())
        } else {
            "-".to_string()
        };
        let prefix = match entry.entry_type {
            EntryType::Directory => "d ",
            EntryType::Symlink => "l ",
            _ => "  ",
        };
        outln!(
            out,
            "{} {} {ratio:>6} {:>8}  {prefix}{}",
            styler.size(&format!("{:>10}", entry.size)),
            styler.size(&format!("{:>10}", entry.compressed_size)),
            entry.method.name(),
            styled_name(item, &entry.name, styler)
        );
        total_size = total_size.saturating_add(entry.size);
        total_compressed = total_compressed.saturating_add(entry.compressed_size);
    }
    out.line("-".repeat(60))?;
    let ratio = if total_size > 0 {
        (1.0 - total_compressed as f64 / total_size as f64) * 100.0
    } else {
        0.0
    };
    let total = format!(
        "{total_size:>10} {total_compressed:>10} {ratio:>5.1}%          {} files",
        rows.len()
    );
    out.line(styler.size(&total))
}

#[derive(Default)]
struct TreeNode<'a> {
    children: BTreeMap<&'a str, TreeNode<'a>>,
    item: Option<&'a Item>,
}

impl TreeNode<'_> {
    fn is_dir(&self) -> bool {
        !self.children.is_empty() || self.item.is_some_and(Item::is_dir)
    }
}

pub fn print_tree(
    rows: &[Row<'_>],
    verbose: bool,
    out: &mut Out,
    styler: &Styler,
) -> CliResult<()> {
    let mut root = TreeNode::default();
    for (_, item) in rows {
        let mut node = &mut root;
        for part in item.name().split('/').filter(|part| !part.is_empty()) {
            node = node.children.entry(part).or_default();
        }
        node.item = Some(item);
    }

    // An explicit stack: nesting depth is up to whoever made the archive.
    struct Pending<'a> {
        name: &'a str,
        node: TreeNode<'a>,
        own_prefix: String,
        child_prefix: String,
    }
    fn push<'a>(stack: &mut Vec<Pending<'a>>, node: TreeNode<'a>, prefix: &str, is_root: bool) {
        let mut children: Vec<_> = node.children.into_iter().collect();
        // Directories first; the map already keeps names in order.
        children.sort_by_key(|(_, child)| !child.is_dir());
        let count = children.len();
        for (index, (name, node)) in children.into_iter().enumerate().rev() {
            let (own_prefix, child_prefix) = match (is_root, index + 1 == count) {
                (true, _) => (String::new(), String::new()),
                (false, true) => (format!("{prefix}└── "), format!("{prefix}    ")),
                (false, false) => (format!("{prefix}├── "), format!("{prefix}│   ")),
            };
            stack.push(Pending {
                name,
                node,
                own_prefix,
                child_prefix,
            });
        }
    }

    let mut stack = Vec::new();
    push(&mut stack, root, "", true);
    while let Some(next) = stack.pop() {
        let is_dir = next.node.is_dir();
        let (name, slash) = if is_dir {
            (styler.dir_entry(next.name).to_string(), "/")
        } else {
            (styler.file_entry(next.name).to_string(), "")
        };
        match next.node.item {
            Some(item) if verbose => {
                let size = if is_dir {
                    "-".to_string()
                } else {
                    format_size(item.entry.size)
                };
                outln!(
                    out,
                    "{}{name}{slash} [{}]",
                    next.own_prefix,
                    styler.size(&size)
                );
            }
            _ => outln!(out, "{}{name}{slash}", next.own_prefix),
        }
        push(&mut stack, next.node, &next.child_prefix, false);
    }
    Ok(())
}

fn format_size(size: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;

    if size >= GB {
        format!("{:.1} GB", size as f64 / GB as f64)
    } else if size >= MB {
        format!("{:.1} MB", size as f64 / MB as f64)
    } else if size >= KB {
        format!("{:.1} KB", size as f64 / KB as f64)
    } else {
        format!("{size} B")
    }
}
