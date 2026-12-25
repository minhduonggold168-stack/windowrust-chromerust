use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationReport {
    pub copied_profile: bool,
    pub copied_db: bool,
    pub files_copied: usize,
    pub files_skipped: usize,
}

fn copy_dir_recursive(src: &Path, dst: &Path, report: &mut MigrationReport) {
    if std::fs::create_dir_all(dst).is_err() {
        report.files_skipped += 1;
        return;
    }
    let Ok(entries) = std::fs::read_dir(src) else {
        report.files_skipped += 1;
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name();
        let target = dst.join(&file_name);
        let name_str = file_name.to_string_lossy();
        if name_str.eq_ignore_ascii_case("lockfile")
            || name_str.eq_ignore_ascii_case("SingletonLock")
            || name_str.eq_ignore_ascii_case("SingletonCookie")
            || name_str.eq_ignore_ascii_case("SingletonSocket")
        {
            report.files_skipped += 1;
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            report.files_skipped += 1;
            continue;
        };
        if ft.is_dir() {
            copy_dir_recursive(&path, &target, report);
        } else if ft.is_file() {
            if target.exists() {
                continue;
            }
            match std::fs::copy(&path, &target) {
                Ok(_) => report.files_copied += 1,
                Err(_) => report.files_skipped += 1,
            }
        }
    }
}

/// One-time non-destructive copy migration from legacy `rust-yt-browser` to `chrome-rust`.
/// Never overwrites existing destination items and never deletes `old_dir`.
pub fn migrate_legacy_data(old_dir: &Path, new_dir: &Path) -> MigrationReport {
    let mut report = MigrationReport::default();
    let _ = std::fs::create_dir_all(new_dir);
    let _ = std::fs::create_dir_all(new_dir.join("bin"));
    let _ = std::fs::create_dir_all(new_dir.join("tools"));

    // One-time non-destructive copy of `chrome-rust/profile` -> `chrome-rust/webview2`
    let local_old_profile = new_dir.join("profile");
    let new_wv2 = new_dir.join("webview2");
    if !new_wv2.exists() && local_old_profile.is_dir() {
        let before = report.files_copied;
        copy_dir_recursive(&local_old_profile, &new_wv2, &mut report);
        report.copied_profile = report.files_copied > before || new_wv2.exists();
    }

    if !old_dir.exists() || old_dir == new_dir {
        return report;
    }

    let old_db = old_dir.join("browser.db");
    let new_db = new_dir.join("browser.db");
    if !new_db.exists() && old_db.is_file() {
        if std::fs::copy(&old_db, &new_db).is_ok() {
            report.copied_db = true;
            report.files_copied += 1;
            for suffix in ["-wal", "-shm"] {
                let s = old_dir.join(format!("browser.db{suffix}"));
                let d = new_dir.join(format!("browser.db{suffix}"));
                if s.is_file() && !d.exists() {
                    match std::fs::copy(&s, &d) {
                        Ok(_) => report.files_copied += 1,
                        Err(_) => report.files_skipped += 1,
                    }
                }
            }
        } else {
            report.files_skipped += 1;
        }
    }

    let old_profile = old_dir.join("profile");
    if !new_wv2.exists() && old_profile.is_dir() {
        let before = report.files_copied;
        copy_dir_recursive(&old_profile, &new_wv2, &mut report);
        report.copied_profile = report.files_copied > before || new_wv2.exists();
    }

    report
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub last_visited: i64,
    pub visit_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BookmarkEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub folder: String,
    pub sort_order: i64,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadEntry {
    pub id: i64,
    pub kind: String,
    pub filename: String,
    pub path: String,
    pub url: String,
    pub size_bytes: Option<i64>,
    pub status: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BrowserSettings {
    pub search_engine: String,
    pub homepage: String,
    pub download_dir: String,
    pub restore_session: bool,
    pub tab_sleep_minutes: u32,
    pub start_on_new_tab: bool,
    pub bookmarks_bar_visible: bool,
    pub tools_dir: String,
    pub adblock_enabled: bool,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            search_engine: "google".to_string(),
            homepage: "chromerust://newtab".to_string(),
            download_dir: String::new(),
            restore_session: true,
            tab_sleep_minutes: 15,
            start_on_new_tab: true,
            bookmarks_bar_visible: true,
            tools_dir: String::new(),
            adblock_enabled: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionTab {
    pub position: i64,
    pub url: String,
    pub title: String,
    pub is_active: bool,
    pub is_pinned: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OmniboxSuggestion {
    pub kind: String,
    pub title: String,
    pub url: String,
}

pub struct BrowserDb {
    conn: Connection,
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn should_record_url(url: &str) -> bool {
    let t = url.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    !(lower.starts_with("about:")
        || lower.starts_with("chromerust://")
        || lower.starts_with("https://chromerust.internal")
        || lower.starts_with("rustyt://")
        || lower.starts_with("https://rustyt.internal")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("javascript:")
        || lower.starts_with("view-source:"))
}

fn normalize_legacy_homepage(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("rustyt://") {
        let path = rest.trim_matches('/');
        match path {
            "" | "newtab" => "chromerust://newtab".to_string(),
            "history" => "chromerust://history".to_string(),
            "bookmarks" => "chromerust://bookmarks".to_string(),
            "downloads" => "chromerust://downloads".to_string(),
            "settings" => "chromerust://settings".to_string(),
            _ => "chromerust://newtab".to_string(),
        }
    } else {
        trimmed.to_string()
    }
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
}

fn extract_attr_value(tag_inner: &str, attr_name: &str) -> Option<String> {
    let lower = tag_inner.to_ascii_lowercase();
    let target = format!("{attr_name}=");
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find(&target) {
        let pos = search_from + rel;
        let boundary_ok = pos == 0
            || lower.as_bytes()[pos - 1].is_ascii_whitespace()
            || lower.as_bytes()[pos - 1] == b'<';
        if !boundary_ok {
            search_from = pos + target.len();
            continue;
        }
        let val_start = pos + target.len();
        let rest = &tag_inner[val_start..];
        let trimmed = rest.trim_start();
        if let Some(q) = trimmed.chars().next() {
            if q == '"' || q == '\'' {
                let after = &trimmed[1..];
                if let Some(end) = after.find(q) {
                    return Some(html_unescape(&after[..end]));
                }
            } else {
                let end = trimmed
                    .find(|c: char| c.is_ascii_whitespace() || c == '>')
                    .unwrap_or(trimmed.len());
                return Some(html_unescape(&trimmed[..end]));
            }
        }
        return None;
    }
    None
}

fn parse_netscape_bookmarks_html(html: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut folder_stack: Vec<String> = Vec::new();
    let mut pending_folder: Option<String> = None;
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let Some(rel_lt) = lower[i..].find('<') else {
            break;
        };
        let lt = i + rel_lt;
        let Some(rel_gt) = lower[lt..].find('>') else {
            break;
        };
        let gt = lt + rel_gt;
        let tag_lower = lower[lt + 1..gt].trim();
        let tag_orig = html[lt + 1..gt].trim();

        if tag_lower.starts_with("h3") && (tag_lower.len() == 2 || tag_lower.as_bytes()[2].is_ascii_whitespace()) {
            let content_start = gt + 1;
            if let Some(close_rel) = lower[content_start..].find("</h3") {
                let title = html_unescape(html[content_start..content_start + close_rel].trim());
                if !title.is_empty() {
                    pending_folder = Some(title);
                }
                if let Some(end_close) = lower[content_start + close_rel..].find('>') {
                    i = content_start + close_rel + end_close + 1;
                    continue;
                }
            }
        } else if tag_lower.starts_with("dl") && (tag_lower.len() == 2 || tag_lower.as_bytes()[2].is_ascii_whitespace()) {
            if let Some(f) = pending_folder.take() {
                folder_stack.push(f);
            } else if !folder_stack.is_empty() {
                folder_stack.push(folder_stack.last().cloned().unwrap_or_default());
            }
        } else if tag_lower.starts_with("/dl") {
            let _ = folder_stack.pop();
        } else if tag_lower.starts_with('a')
            && (tag_lower.len() == 1 || tag_lower.as_bytes()[1].is_ascii_whitespace())
        {
            if let Some(href) = extract_attr_value(tag_orig, "href") {
                let href_trimmed = href.trim();
                let href_lower = href_trimmed.to_ascii_lowercase();
                if href_lower.starts_with("http://") || href_lower.starts_with("https://") {
                    let content_start = gt + 1;
                    let title = if let Some(close_rel) = lower[content_start..].find("</a") {
                        let raw_t = html[content_start..content_start + close_rel].trim();
                        let cleaned = html_unescape(raw_t);
                        if let Some(end_close) = lower[content_start + close_rel..].find('>') {
                            i = content_start + close_rel + end_close + 1;
                        } else {
                            i = content_start + close_rel;
                        }
                        if cleaned.is_empty() {
                            href_trimmed.to_string()
                        } else {
                            cleaned
                        }
                    } else {
                        i = gt + 1;
                        href_trimmed.to_string()
                    };
                    let folder = folder_stack
                        .last()
                        .filter(|s| !s.trim().is_empty())
                        .cloned()
                        .unwrap_or_else(|| "Bookmarks".to_string());
                    out.push((href_trimmed.to_string(), title, folder));
                    continue;
                }
            }
        }

        i = gt + 1;
    }

    out
}

impl BrowserDb {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    fn has_column(&self, table: &str, column: &str) -> rusqlite::Result<bool> {
        let sql = format!("PRAGMA table_info({table})");
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name.eq_ignore_ascii_case(column) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn migrate(&self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                last_visited INTEGER NOT NULL,
                visit_count INTEGER NOT NULL DEFAULT 1
            );
            CREATE INDEX IF NOT EXISTS idx_history_last_visited
                ON history (last_visited DESC);

            CREATE TABLE IF NOT EXISTS bookmarks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                folder TEXT NOT NULL DEFAULT 'Bookmarks',
                sort_order INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS downloads (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kind TEXT NOT NULL,
                filename TEXT NOT NULL,
                path TEXT NOT NULL,
                url TEXT NOT NULL,
                size_bytes INTEGER,
                status TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS session_tabs (
                position INTEGER PRIMARY KEY,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                is_active INTEGER NOT NULL DEFAULT 0,
                is_pinned INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS domain_zoom (
                host TEXT PRIMARY KEY,
                zoom REAL NOT NULL
            );

            CREATE TABLE IF NOT EXISTS adblock_whitelist (
                host TEXT PRIMARY KEY
            );",
        )?;

        if !self.has_column("session_tabs", "is_pinned")? {
            self.conn.execute(
                "ALTER TABLE session_tabs ADD COLUMN is_pinned INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }

        Ok(())
    }

    pub fn record_visit(&self, url: &str, title: &str) -> rusqlite::Result<()> {
        if !should_record_url(url) {
            return Ok(());
        }
        let ts = now_unix();
        let clean_title = title.trim();
        let effective_title = if clean_title.is_empty() {
            url.trim()
        } else {
            clean_title
        };
        self.conn.execute(
            "INSERT INTO history (url, title, last_visited, visit_count)
             VALUES (?1, ?2, ?3, 1)
             ON CONFLICT(url) DO UPDATE SET
                 title = CASE WHEN ?4 = '' THEN history.title ELSE ?4 END,
                 last_visited = ?3,
                 visit_count = history.visit_count + 1",
            params![url.trim(), effective_title, ts, clean_title],
        )?;
        Ok(())
    }

    pub fn search_history(&self, query: &str, limit: usize) -> rusqlite::Result<Vec<HistoryEntry>> {
        let q = query.trim();
        let lim = limit.clamp(1, 500) as i64;
        if q.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT id, url, title, last_visited, visit_count
                 FROM history
                 ORDER BY last_visited DESC
                 LIMIT ?1",
            )?;
            let rows = stmt
                .query_map(params![lim], |r| {
                    Ok(HistoryEntry {
                        id: r.get(0)?,
                        url: r.get(1)?,
                        title: r.get(2)?,
                        last_visited: r.get(3)?,
                        visit_count: r.get(4)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            return Ok(rows);
        }

        let pat = format!("%{}%", q.to_lowercase());
        let mut stmt = self.conn.prepare(
            "SELECT id, url, title, last_visited, visit_count
             FROM history
             WHERE lower(url) LIKE ?1 OR lower(title) LIKE ?1
             ORDER BY last_visited DESC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![pat, lim], |r| {
                Ok(HistoryEntry {
                    id: r.get(0)?,
                    url: r.get(1)?,
                    title: r.get(2)?,
                    last_visited: r.get(3)?,
                    visit_count: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn top_sites(&self, limit: usize) -> rusqlite::Result<Vec<HistoryEntry>> {
        let lim = limit.clamp(1, 24) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, url, title, last_visited, visit_count
             FROM history
             ORDER BY visit_count DESC, last_visited DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![lim], |r| {
                Ok(HistoryEntry {
                    id: r.get(0)?,
                    url: r.get(1)?,
                    title: r.get(2)?,
                    last_visited: r.get(3)?,
                    visit_count: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn delete_history(&self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM history WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn clear_history(&self) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    pub fn clear_history_since(&self, since_unix: i64) -> rusqlite::Result<()> {
        if since_unix <= 0 {
            self.clear_history()
        } else {
            self.conn.execute(
                "DELETE FROM history WHERE last_visited >= ?1",
                params![since_unix],
            )?;
            Ok(())
        }
    }

    pub fn list_bookmarks(&self) -> rusqlite::Result<Vec<BookmarkEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, url, title, folder, sort_order, created_at
             FROM bookmarks
             ORDER BY sort_order ASC, created_at DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(BookmarkEntry {
                    id: r.get(0)?,
                    url: r.get(1)?,
                    title: r.get(2)?,
                    folder: r.get(3)?,
                    sort_order: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn is_bookmarked(&self, url: &str) -> rusqlite::Result<bool> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM bookmarks WHERE url = ?1 LIMIT 1",
                params![url.trim()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn add_bookmark(&self, url: &str, title: &str, folder: &str) -> rusqlite::Result<()> {
        let clean_url = url.trim();
        if clean_url.is_empty() {
            return Ok(());
        }
        let clean_title = if title.trim().is_empty() {
            clean_url
        } else {
            title.trim()
        };
        let clean_folder = if folder.trim().is_empty() {
            "Bookmarks"
        } else {
            folder.trim()
        };
        let next_order: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM bookmarks",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        self.conn.execute(
            "INSERT INTO bookmarks (url, title, folder, sort_order, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(url) DO UPDATE SET title = ?2, folder = ?3",
            params![clean_url, clean_title, clean_folder, next_order, now_unix()],
        )?;
        Ok(())
    }

    pub fn edit_bookmark(
        &self,
        id: i64,
        title: &str,
        url: &str,
        folder: &str,
    ) -> rusqlite::Result<()> {
        let clean_url = url.trim();
        if clean_url.is_empty() {
            return Ok(());
        }
        let clean_title = if title.trim().is_empty() {
            clean_url
        } else {
            title.trim()
        };
        let clean_folder = if folder.trim().is_empty() {
            "Bookmarks"
        } else {
            folder.trim()
        };
        self.conn.execute(
            "UPDATE bookmarks SET title = ?1, url = ?2, folder = ?3 WHERE id = ?4",
            params![clean_title, clean_url, clean_folder, id],
        )?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn reorder_bookmarks(&self, ids: &[i64]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (idx, id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE bookmarks SET sort_order = ?1 WHERE id = ?2",
                params![idx as i64, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn import_bookmarks_html(&self, html: &str) -> rusqlite::Result<usize> {
        let entries = parse_netscape_bookmarks_html(html);
        let mut count = 0usize;
        let tx = self.conn.unchecked_transaction()?;
        let mut next_order: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM bookmarks",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let ts = now_unix();
        for (url, title, folder) in entries {
            let changed = tx.execute(
                "INSERT INTO bookmarks (url, title, folder, sort_order, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(url) DO UPDATE SET title = excluded.title, folder = excluded.folder",
                params![url, title, folder, next_order, ts],
            )?;
            if changed > 0 {
                next_order += 1;
                count += 1;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn toggle_bookmark(&self, url: &str, title: &str) -> rusqlite::Result<bool> {
        let clean_url = url.trim();
        if !should_record_url(clean_url) {
            return Ok(false);
        }
        if self.is_bookmarked(clean_url)? {
            self.conn
                .execute("DELETE FROM bookmarks WHERE url = ?1", params![clean_url])?;
            Ok(false)
        } else {
            self.add_bookmark(clean_url, title, "Bookmarks")?;
            Ok(true)
        }
    }

    pub fn delete_bookmark(&self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM bookmarks WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn insert_download(
        &self,
        kind: &str,
        filename: &str,
        path: &str,
        url: &str,
        size_bytes: Option<i64>,
        status: &str,
    ) -> rusqlite::Result<i64> {
        self.conn.execute(
            "INSERT INTO downloads (kind, filename, path, url, size_bytes, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![kind, filename, path, url, size_bytes, status, now_unix()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_download(
        &self,
        id: i64,
        status: &str,
        size_bytes: Option<i64>,
        path: Option<&str>,
    ) -> rusqlite::Result<()> {
        match path {
            Some(p) => {
                let fname = Path::new(p)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                self.conn.execute(
                    "UPDATE downloads
                     SET status = ?1,
                         size_bytes = COALESCE(?2, size_bytes),
                         path = ?3,
                         filename = CASE WHEN ?4 = '' THEN filename ELSE ?4 END
                     WHERE id = ?5",
                    params![status, size_bytes, p, fname, id],
                )?;
            }
            None => {
                self.conn.execute(
                    "UPDATE downloads
                     SET status = ?1,
                         size_bytes = COALESCE(?2, size_bytes)
                     WHERE id = ?3",
                    params![status, size_bytes, id],
                )?;
            }
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn list_downloads(&self, limit: usize) -> rusqlite::Result<Vec<DownloadEntry>> {
        self.list_downloads_filtered("all", limit)
    }

    pub fn list_downloads_filtered(
        &self,
        kind: &str,
        limit: usize,
    ) -> rusqlite::Result<Vec<DownloadEntry>> {
        let lim = limit.clamp(1, 500) as i64;
        let k = kind.trim().to_ascii_lowercase();
        let rows = match k.as_str() {
            "video" => {
                let mut stmt = self.conn.prepare(
                    "SELECT id, kind, filename, path, url, size_bytes, status, created_at
                     FROM downloads
                     WHERE lower(kind) IN ('video', 'yt')
                     ORDER BY created_at DESC, id DESC
                     LIMIT ?1",
                )?;
                let res = stmt
                    .query_map(params![lim], row_to_download)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                res
            }
            "audio" | "thumbnail" | "web" => {
                let mut stmt = self.conn.prepare(
                    "SELECT id, kind, filename, path, url, size_bytes, status, created_at
                     FROM downloads
                     WHERE lower(kind) = ?1
                     ORDER BY created_at DESC, id DESC
                     LIMIT ?2",
                )?;
                let res = stmt
                    .query_map(params![k, lim], row_to_download)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                res
            }
            _ => {
                let mut stmt = self.conn.prepare(
                    "SELECT id, kind, filename, path, url, size_bytes, status, created_at
                     FROM downloads
                     ORDER BY created_at DESC, id DESC
                     LIMIT ?1",
                )?;
                let res = stmt
                    .query_map(params![lim], row_to_download)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                res
            }
        };
        Ok(rows)
    }

    pub fn delete_download(&self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM downloads WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn clear_downloads(&self) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM downloads", [])?;
        Ok(())
    }

    pub fn clear_downloads_since(&self, since_unix: i64) -> rusqlite::Result<()> {
        if since_unix <= 0 {
            self.clear_downloads()
        } else {
            self.conn.execute(
                "DELETE FROM downloads WHERE created_at >= ?1",
                params![since_unix],
            )?;
            Ok(())
        }
    }

    pub fn get_domain_zoom(&self, host: &str) -> rusqlite::Result<Option<f64>> {
        let h = host.trim().to_ascii_lowercase();
        if h.is_empty() {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT zoom FROM domain_zoom WHERE host = ?1 LIMIT 1",
                params![h],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn set_domain_zoom(&self, host: &str, zoom: f64) -> rusqlite::Result<()> {
        let h = host.trim().to_ascii_lowercase();
        if h.is_empty() {
            return Ok(());
        }
        let clamped = zoom.clamp(0.5, 3.0);
        if (clamped - 1.0).abs() < 0.01 {
            self.conn
                .execute("DELETE FROM domain_zoom WHERE host = ?1", params![h])?;
        } else {
            self.conn.execute(
                "INSERT INTO domain_zoom (host, zoom) VALUES (?1, ?2)
                 ON CONFLICT(host) DO UPDATE SET zoom = ?2",
                params![h, clamped],
            )?;
        }
        Ok(())
    }

    pub fn list_adblock_whitelist(&self) -> rusqlite::Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT host FROM adblock_whitelist ORDER BY host ASC")?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    #[allow(dead_code)]
    pub fn is_adblock_whitelisted(&self, host: &str) -> rusqlite::Result<bool> {
        let h = host.trim().to_ascii_lowercase();
        if h.is_empty() {
            return Ok(false);
        }
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT host FROM adblock_whitelist WHERE host = ?1 LIMIT 1",
                params![h],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn set_adblock_whitelisted(&self, host: &str, allowed: bool) -> rusqlite::Result<()> {
        let h = host.trim().to_ascii_lowercase();
        if h.is_empty() {
            return Ok(());
        }
        if allowed {
            self.conn.execute(
                "INSERT OR IGNORE INTO adblock_whitelist (host) VALUES (?1)",
                params![h],
            )?;
        } else {
            self.conn
                .execute("DELETE FROM adblock_whitelist WHERE host = ?1", params![h])?;
        }
        Ok(())
    }

    pub fn suggest_omnibox(
        &self,
        query: &str,
        search_engine: &str,
        limit: usize,
    ) -> rusqlite::Result<Vec<OmniboxSuggestion>> {
        let q = query.trim();
        let max_items = limit.clamp(1, 12);
        let mut out: Vec<OmniboxSuggestion> = Vec::new();
        let mut seen_urls: HashSet<String> = HashSet::new();

        if q.is_empty() {
            return Ok(out);
        }
        let q_lower = q.to_lowercase();

        let search_label = match search_engine {
            "duckduckgo" => format!("Tìm kiếm DuckDuckGo: {q}"),
            "bing" => format!("Tìm kiếm Bing: {q}"),
            _ => format!("Tìm kiếm Google: {q}"),
        };

        // Rank bookmarks first (prefix match beats substring match)
        let mut bms = self.list_bookmarks()?;
        bms.retain(|b| {
            b.title.to_lowercase().contains(&q_lower) || b.url.to_lowercase().contains(&q_lower)
        });
        bms.sort_by_key(|b| {
            let t = b.title.to_lowercase();
            let u = b.url.to_lowercase();
            let host = u
                .strip_prefix("https://")
                .or_else(|| u.strip_prefix("http://"))
                .unwrap_or(&u)
                .trim_start_matches("www.");
            let tier = if t.starts_with(&q_lower) || host.starts_with(&q_lower) {
                0
            } else {
                1
            };
            (tier, b.sort_order)
        });

        for b in bms {
            if out.len() >= max_items.saturating_sub(1) {
                break;
            }
            if seen_urls.insert(b.url.clone()) {
                out.push(OmniboxSuggestion {
                    kind: "bookmark".to_string(),
                    title: b.title,
                    url: b.url,
                });
            }
        }

        // History matches ranked by prefix + visit_count + recency
        let mut hist = self.search_history(q, 30)?;
        hist.sort_by(|a, b| {
            let score = |e: &HistoryEntry| -> (u8, std::cmp::Reverse<i64>, std::cmp::Reverse<i64>) {
                let t = e.title.to_lowercase();
                let u = e.url.to_lowercase();
                let host = u
                    .strip_prefix("https://")
                    .or_else(|| u.strip_prefix("http://"))
                    .unwrap_or(&u)
                    .trim_start_matches("www.");
                let tier = if t.starts_with(&q_lower) || host.starts_with(&q_lower) {
                    0
                } else {
                    1
                };
                (tier, std::cmp::Reverse(e.visit_count), std::cmp::Reverse(e.last_visited))
            };
            score(a).cmp(&score(b))
        });

        for h in hist {
            if out.len() >= max_items.saturating_sub(1) {
                break;
            }
            if seen_urls.insert(h.url.clone()) {
                out.push(OmniboxSuggestion {
                    kind: "history".to_string(),
                    title: h.title,
                    url: h.url,
                });
            }
        }

        out.push(OmniboxSuggestion {
            kind: "search".to_string(),
            title: search_label,
            url: q.to_string(),
        });

        Ok(out)
    }

    fn get_setting(&self, key: &str) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
    }

    fn set_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn load_settings(&self) -> rusqlite::Result<BrowserSettings> {
        let mut s = BrowserSettings::default();
        if let Some(v) = self.get_setting("search_engine")? {
            if matches!(v.as_str(), "google" | "duckduckgo" | "bing") {
                s.search_engine = v;
            }
        }
        if let Some(v) = self.get_setting("homepage")? {
            let norm = normalize_legacy_homepage(&v);
            if !norm.is_empty() {
                s.homepage = norm;
            }
        }
        if let Some(v) = self.get_setting("download_dir")? {
            s.download_dir = v;
        }
        if let Some(v) = self.get_setting("restore_session")? {
            s.restore_session = v != "false" && v != "0";
        }
        if let Some(v) = self.get_setting("tab_sleep_minutes")? {
            if let Ok(m) = v.parse::<u32>() {
                s.tab_sleep_minutes = m.clamp(0, 240);
            }
        }
        if let Some(v) = self.get_setting("start_on_new_tab")? {
            s.start_on_new_tab = v != "false" && v != "0";
        }
        if let Some(v) = self.get_setting("bookmarks_bar_visible")? {
            s.bookmarks_bar_visible = v != "false" && v != "0";
        }
        if let Some(v) = self.get_setting("tools_dir")? {
            s.tools_dir = v;
        }
        if let Some(v) = self.get_setting("adblock_enabled")? {
            s.adblock_enabled = v == "true" || v == "1";
        }
        Ok(s)
    }

    pub fn save_settings(&self, s: &BrowserSettings) -> rusqlite::Result<()> {
        let engine = match s.search_engine.as_str() {
            "duckduckgo" => "duckduckgo",
            "bing" => "bing",
            _ => "google",
        };
        self.set_setting("search_engine", engine)?;
        self.set_setting("homepage", s.homepage.trim())?;
        self.set_setting("download_dir", s.download_dir.trim())?;
        self.set_setting("restore_session", if s.restore_session { "1" } else { "0" })?;
        self.set_setting(
            "tab_sleep_minutes",
            &s.tab_sleep_minutes.clamp(0, 240).to_string(),
        )?;
        self.set_setting(
            "start_on_new_tab",
            if s.start_on_new_tab { "1" } else { "0" },
        )?;
        self.set_setting(
            "bookmarks_bar_visible",
            if s.bookmarks_bar_visible { "1" } else { "0" },
        )?;
        self.set_setting("tools_dir", s.tools_dir.trim())?;
        self.set_setting("adblock_enabled", if s.adblock_enabled { "1" } else { "0" })?;
        Ok(())
    }

    pub fn resolved_download_dir(settings: &BrowserSettings) -> PathBuf {
        let raw = settings.download_dir.trim();
        let candidate = if !raw.is_empty() {
            let p = PathBuf::from(raw);
            if p.is_absolute() && !crate::shell_io::is_onedrive_path(&p) {
                Some(p)
            } else {
                None
            }
        } else {
            None
        };
        crate::shell_io::resolve_real_downloads_dir(
            candidate.or_else(dirs::download_dir),
            std::env::var_os("USERPROFILE").map(PathBuf::from),
        )
    }

    pub fn resolved_tools_dir(settings: &BrowserSettings, app_data_dir: &Path) -> PathBuf {
        let raw = settings.tools_dir.trim();
        if raw.is_empty() {
            app_data_dir.join("bin")
        } else {
            let p = PathBuf::from(raw);
            if p.is_absolute() {
                p
            } else {
                app_data_dir.join("bin")
            }
        }
    }

    pub fn save_session(&self, tabs: &[(String, String, bool, bool)]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM session_tabs", [])?;
        for (idx, (url, title, active, pinned)) in tabs.iter().enumerate() {
            tx.execute(
                "INSERT INTO session_tabs (position, url, title, is_active, is_pinned)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    idx as i64,
                    url,
                    title,
                    if *active { 1 } else { 0 },
                    if *pinned { 1 } else { 0 }
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_session(&self) -> rusqlite::Result<Vec<SessionTab>> {
        let mut stmt = self.conn.prepare(
            "SELECT position, url, title, is_active, is_pinned
             FROM session_tabs
             ORDER BY position ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SessionTab {
                    position: r.get(0)?,
                    url: r.get(1)?,
                    title: r.get(2)?,
                    is_active: r.get::<_, i64>(3)? != 0,
                    is_pinned: r.get::<_, i64>(4)? != 0,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

fn row_to_download(r: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadEntry> {
    Ok(DownloadEntry {
        id: r.get(0)?,
        kind: r.get(1)?,
        filename: r.get(2)?,
        path: r.get(3)?,
        url: r.get(4)?,
        size_bytes: r.get(5)?,
        status: r.get(6)?,
        created_at: r.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_migration_roundtrip() {
        let db = BrowserDb::open_in_memory().unwrap();
        let def = db.load_settings().unwrap();
        assert_eq!(def.search_engine, "google");
        assert_eq!(def.homepage, "chromerust://newtab");
        assert!(def.restore_session);
        assert_eq!(def.tab_sleep_minutes, 15);
        assert!(def.start_on_new_tab);
        assert!(def.bookmarks_bar_visible);
        assert!(!def.adblock_enabled);

        let updated = BrowserSettings {
            search_engine: "duckduckgo".to_string(),
            homepage: "https://example.org".to_string(),
            download_dir: "custom".to_string(),
            restore_session: false,
            tab_sleep_minutes: 30,
            start_on_new_tab: false,
            bookmarks_bar_visible: false,
            tools_dir: "tools_custom".to_string(),
            adblock_enabled: true,
        };
        db.save_settings(&updated).unwrap();
        assert_eq!(db.load_settings().unwrap(), updated);

        db.set_setting("homepage", "rustyt://bookmarks").unwrap();
        assert_eq!(db.load_settings().unwrap().homepage, "chromerust://bookmarks");
    }

    #[test]
    fn legacy_data_migration_copies_safely_without_deleting_source() {
        let base = std::env::temp_dir().join(format!(
            "chrome_rust_mig_test_{}",
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let old_dir = base.join("rust-yt-browser");
        let new_dir = base.join("chrome-rust");
        std::fs::create_dir_all(old_dir.join("profile/Default")).unwrap();
        std::fs::write(old_dir.join("browser.db"), b"db-v1").unwrap();
        std::fs::write(old_dir.join("profile/Default/Cookies"), b"cookie-v1").unwrap();

        let rep1 = migrate_legacy_data(&old_dir, &new_dir);
        assert!(rep1.copied_db);
        assert!(rep1.copied_profile);
        assert_eq!(std::fs::read(new_dir.join("browser.db")).unwrap(), b"db-v1");
        assert_eq!(
            std::fs::read(new_dir.join("webview2/Default/Cookies")).unwrap(),
            b"cookie-v1"
        );
        // Source MUST remain intact
        assert!(old_dir.join("browser.db").exists());
        assert!(old_dir.join("profile/Default/Cookies").exists());

        // Second run must NOT overwrite existing destination files
        std::fs::write(new_dir.join("browser.db"), b"db-v2-modified").unwrap();
        let rep2 = migrate_legacy_data(&old_dir, &new_dir);
        assert!(!rep2.copied_db);
        assert!(!rep2.copied_profile);
        assert_eq!(
            std::fs::read(new_dir.join("browser.db")).unwrap(),
            b"db-v2-modified"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn history_upsert_search_delete_clear() {
        let db = BrowserDb::open_in_memory().unwrap();
        db.record_visit("about:blank", "Blank").unwrap();
        db.record_visit("chromerust://newtab", "New Tab").unwrap();
        db.record_visit("https://chromerust.internal/settings", "Settings")
            .unwrap();
        db.record_visit("rustyt://newtab", "Old New Tab").unwrap();
        db.record_visit("view-source:https://example.org", "Source")
            .unwrap();
        assert!(db.search_history("", 10).unwrap().is_empty());

        db.record_visit("https://github.com/rust-lang", "Rust GitHub")
            .unwrap();
        db.record_visit("https://github.com/rust-lang", "Rust Org")
            .unwrap();
        db.record_visit("https://www.youtube.com", "YouTube")
            .unwrap();

        let all = db.search_history("", 10).unwrap();
        assert_eq!(all.len(), 2);

        let found = db.search_history("rust org", 10).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].visit_count, 2);

        db.delete_history(found[0].id).unwrap();
        assert_eq!(db.search_history("", 10).unwrap().len(), 1);

        db.clear_history().unwrap();
        assert!(db.search_history("", 10).unwrap().is_empty());
    }

    #[test]
    fn bookmarks_toggle_edit_reorder_and_import_html() {
        let db = BrowserDb::open_in_memory().unwrap();
        let url = "https://doc.rust-lang.org";
        assert!(!db.is_bookmarked(url).unwrap());
        assert!(db.toggle_bookmark(url, "The Rust Book").unwrap());
        assert!(db.is_bookmarked(url).unwrap());

        let list = db.list_bookmarks().unwrap();
        assert_eq!(list.len(), 1);
        db.edit_bookmark(list[0].id, "Rust Book Edited", url, "Dev")
            .unwrap();
        assert_eq!(db.list_bookmarks().unwrap()[0].title, "Rust Book Edited");
        assert_eq!(db.list_bookmarks().unwrap()[0].folder, "Dev");

        assert!(!db.toggle_bookmark(url, "The Rust Book").unwrap());
        assert!(db.list_bookmarks().unwrap().is_empty());

        let netscape = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
        <DL><p>
          <DT><H3 ADD_DATE="1">Dev Tools</H3>
          <DL><p>
            <DT><A HREF="https://github.com/rust-lang/rust">Rust &amp; Cargo</A>
            <DT><A HREF="https://crates.io">Crates</A>
            <DT><A HREF="javascript:alert(1)">Bad</A>
          </DL><p>
          <DT><A HREF="https://www.youtube.com">YouTube</A>
        </DL><p>"#;
        let imported = db.import_bookmarks_html(netscape).unwrap();
        assert_eq!(imported, 3);
        let bms = db.list_bookmarks().unwrap();
        assert_eq!(bms.len(), 3);
        assert!(bms
            .iter()
            .any(|b| b.title == "Rust & Cargo" && b.folder == "Dev Tools"));
        assert!(bms
            .iter()
            .any(|b| b.url == "https://www.youtube.com" && b.folder == "Bookmarks"));

        let ids: Vec<i64> = bms.iter().rev().map(|b| b.id).collect();
        db.reorder_bookmarks(&ids).unwrap();
        assert_eq!(db.list_bookmarks().unwrap()[0].id, ids[0]);
    }

    #[test]
    fn omnibox_suggestion_ranking() {
        let db = BrowserDb::open_in_memory().unwrap();
        db.add_bookmark("https://github.com/trending", "GitHub Trending", "Dev")
            .unwrap();
        db.record_visit("https://example.org/about-git", "About Git")
            .unwrap();
        db.record_visit("https://git-scm.com", "Git SCM").unwrap();
        db.record_visit("https://git-scm.com", "Git SCM").unwrap();

        let sugs = db.suggest_omnibox("git", "google", 6).unwrap();
        assert_eq!(sugs[0].kind, "bookmark");
        assert!(sugs[0].title.contains("GitHub"));
        assert_eq!(sugs[1].kind, "history");
        assert_eq!(sugs[1].url, "https://git-scm.com");
        assert_eq!(sugs.last().unwrap().kind, "search");
    }

    #[test]
    fn downloads_filter_and_domain_zoom_and_whitelist() {
        let db = BrowserDb::open_in_memory().unwrap();
        db.insert_download("web", "a.zip", "a.zip", "https://e.org/a", Some(10), "done")
            .unwrap();
        db.insert_download("yt", "old.mp4", "old.mp4", "https://youtu.be/1", Some(20), "done")
            .unwrap();
        db.insert_download("video", "v.mp4", "v.mp4", "https://youtu.be/2", Some(30), "done")
            .unwrap();
        db.insert_download("audio", "s.opus", "s.opus", "https://youtu.be/3", Some(40), "done")
            .unwrap();
        db.insert_download("thumbnail", "t.jpg", "t.jpg", "https://i.ytimg.com/1", Some(50), "done")
            .unwrap();

        assert_eq!(db.list_downloads_filtered("all", 20).unwrap().len(), 5);
        assert_eq!(db.list_downloads_filtered("video", 20).unwrap().len(), 2);
        assert_eq!(db.list_downloads_filtered("audio", 20).unwrap().len(), 1);
        assert_eq!(db.list_downloads_filtered("thumbnail", 20).unwrap().len(), 1);
        assert_eq!(db.list_downloads_filtered("web", 20).unwrap().len(), 1);

        db.set_domain_zoom("youtube.com", 1.25).unwrap();
        assert_eq!(db.get_domain_zoom("YOUTUBE.COM").unwrap(), Some(1.25));
        db.set_domain_zoom("youtube.com", 1.0).unwrap();
        assert_eq!(db.get_domain_zoom("youtube.com").unwrap(), None);

        assert!(!db.is_adblock_whitelisted("example.org").unwrap());
        db.set_adblock_whitelisted("Example.ORG", true).unwrap();
        assert!(db.is_adblock_whitelisted("example.org").unwrap());
        assert_eq!(db.list_adblock_whitelist().unwrap(), vec!["example.org"]);
        db.set_adblock_whitelisted("example.org", false).unwrap();
        assert!(!db.is_adblock_whitelisted("example.org").unwrap());
    }

    #[test]
    fn session_save_and_restore_with_pins() {
        let db = BrowserDb::open_in_memory().unwrap();
        let tabs = vec![
            (
                "chromerust://newtab".to_string(),
                "Tab mới".to_string(),
                false,
                true,
            ),
            (
                "https://www.youtube.com".to_string(),
                "YouTube".to_string(),
                true,
                false,
            ),
        ];
        db.save_session(&tabs).unwrap();
        let loaded = db.load_session().unwrap();
        assert_eq!(loaded.len(), 2);
        assert!(loaded[0].is_pinned);
        assert!(!loaded[0].is_active);
        assert!(!loaded[1].is_pinned);
        assert!(loaded[1].is_active);
    }
}
