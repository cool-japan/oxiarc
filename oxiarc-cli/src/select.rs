//! Choosing entries by name.
//!
//! Every pattern is first compared literally, and only when no entry has
//! exactly that name is it read as a glob. That is what lets
//! `[Content_Types].xml` be named without escaping. In a glob, `*` and `?`
//! also match `/`, so `*.txt` finds `docs/a.txt`.

use crate::error::{CliError, CliResult};
use glob::Pattern;

/// The entries asked for on the command line.
#[derive(Debug, Clone, Copy, Default)]
pub struct Selection<'a> {
    /// Entry names or globs given as arguments; a directory stands for
    /// everything in it. Empty means everything.
    pub names: &'a [String],
    /// `--include` globs. Empty means everything.
    pub include: &'a [String],
    /// `--exclude` globs, which win over everything else.
    pub exclude: &'a [String],
}

/// Outcome of applying a [`Selection`].
pub struct Selected {
    /// Indices of the chosen entries, in archive order.
    pub indices: Vec<usize>,
    /// The `names` that matched nothing.
    pub unmatched: Vec<String>,
}

enum Matcher {
    Exact(String),
    Glob(Pattern),
}

impl Matcher {
    fn new(pattern: &str, all: &[&str]) -> CliResult<Self> {
        let wanted = pattern.trim_end_matches('/');
        let in_dir = |name: &str| {
            name.strip_prefix(wanted)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        if !wanted.is_empty() && all.iter().any(|name| in_dir(name)) {
            return Ok(Self::Exact(wanted.to_string()));
        }
        Pattern::new(pattern)
            .map(Self::Glob)
            .map_err(|e| CliError::usage(format!("invalid pattern '{pattern}': {e}")))
    }

    /// `whole_dirs` makes a literal directory name stand for its contents.
    fn matches(&self, name: &str, whole_dirs: bool) -> bool {
        match self {
            Self::Exact(wanted) => match name.strip_prefix(wanted.as_str()) {
                Some("" | "/") => true,
                Some(rest) => whole_dirs && rest.starts_with('/'),
                None => false,
            },
            Self::Glob(pattern) => {
                pattern.matches(name)
                    || name
                        .strip_suffix('/')
                        .is_some_and(|name| pattern.matches(name))
            }
        }
    }
}

impl Selection<'_> {
    /// Apply the selection to a list of entry names.
    pub fn apply<'n>(&self, names: impl IntoIterator<Item = &'n str>) -> CliResult<Selected> {
        let all: Vec<&str> = names.into_iter().collect();
        let compile = |patterns: &[String]| -> CliResult<Vec<Matcher>> {
            patterns.iter().map(|p| Matcher::new(p, &all)).collect()
        };
        let wanted = compile(self.names)?;
        let include = compile(self.include)?;
        let exclude = compile(self.exclude)?;

        let mut used = vec![false; wanted.len()];
        let mut indices = Vec::new();
        for (index, name) in all.iter().enumerate() {
            let mut named = wanted.is_empty();
            for (matcher, used) in wanted.iter().zip(&mut used) {
                if matcher.matches(name, true) {
                    *used = true;
                    named = true;
                }
            }
            if named
                && (include.is_empty() || include.iter().any(|m| m.matches(name, false)))
                && !exclude.iter().any(|m| m.matches(name, false))
            {
                indices.push(index);
            }
        }
        let unmatched = self
            .names
            .iter()
            .zip(&used)
            .filter(|(_, used)| !**used)
            .map(|(name, _)| name.clone())
            .collect();
        Ok(Selected { indices, unmatched })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 6] = [
        "[Content_Types].xml",
        "C.xml",
        "docs/",
        "docs/a.txt",
        "docs/sub/b.txt",
        "docs2",
    ];

    fn pick(names: &[&str], include: &[&str], exclude: &[&str]) -> Vec<&'static str> {
        let own = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (names, include, exclude) = (own(names), own(include), own(exclude));
        let selection = Selection {
            names: &names,
            include: &include,
            exclude: &exclude,
        };
        selection
            .apply(NAMES)
            .expect("valid patterns")
            .indices
            .into_iter()
            .map(|i| NAMES[i])
            .collect()
    }

    #[test]
    fn literal_names_win_over_globs() {
        assert_eq!(pick(&["[Content_Types].xml"], &[], &[]), [NAMES[0]]);
        assert_eq!(pick(&[], &["[Content_Types].xml"], &[]), [NAMES[0]]);
        // Not a literal name, therefore a character class.
        assert_eq!(pick(&["[ABC].xml"], &[], &[]), ["C.xml"]);
    }

    #[test]
    fn star_crosses_directories() {
        assert_eq!(pick(&[], &["*.txt"], &[]), ["docs/a.txt", "docs/sub/b.txt"]);
        assert_eq!(pick(&[], &["*.txt"], &["docs/sub/*"]), ["docs/a.txt"]);
    }

    #[test]
    fn a_directory_argument_means_its_contents() {
        for name in ["docs", "docs/"] {
            assert_eq!(
                pick(&[name], &[], &[]),
                ["docs/", "docs/a.txt", "docs/sub/b.txt"]
            );
        }
        assert_eq!(pick(&["docs/sub"], &[], &[]), ["docs/sub/b.txt"]);
    }

    #[test]
    fn unmatched_names_are_reported() {
        let names = vec!["docs2".to_string(), "nope".to_string()];
        let selection = Selection {
            names: &names,
            ..Selection::default()
        };
        let selected = selection.apply(NAMES).expect("valid");
        assert_eq!(selected.unmatched, ["nope"]);
    }

    #[test]
    fn invalid_globs_are_usage_errors() {
        let include = vec!["[".to_string()];
        let selection = Selection {
            include: &include,
            ..Selection::default()
        };
        assert_eq!(selection.apply(NAMES).err().map(|e| e.code()), Some(2));
    }
}
