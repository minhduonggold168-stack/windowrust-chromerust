//! Stubbed in WinOS Rust (Start searches installed apps directly without rust-search service).
use std::collections::HashSet;

pub(crate) fn app_dirs<'a>(_exes: impl Iterator<Item = &'a str>, _windir: &str) -> HashSet<String> {
    HashSet::new()
}

pub(crate) fn pick<'a>(_found: &'a [String], _listed: &[&str], _app_dirs: &HashSet<String>, _cap: usize) -> Vec<(String, &'a str)> {
    Vec::new()
}
