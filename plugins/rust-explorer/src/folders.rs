//! rust-explorer: what is remembered about each folder: its sort order and how often it is opened. %APPDATA%\rust-explorer\folders.txt, one folder per line:
//! `column ascending` (or `-`), score, day of the last visit and path, separated by tabs.

use super::*;

const LIMIT: usize = 400; // folders without a sort order of their own; the least used ones are forgotten
const HALF_LIFE: f32 = 30.0; // days after which a visit counts half

#[derive(Clone, Debug, PartialEq)]
struct Folder { sort: Option<(usize, bool)>, score: f32, day: u32, path: String }

impl Folder {
    fn score_on(&self, today: u32) -> f32 { self.score * 0.5f32.powf(today.saturating_sub(self.day) as f32 / HALF_LIFE) }
}

fn parse(text: &str) -> Vec<Folder> {
    text.lines().filter_map(|l| {
        let mut f = l.splitn(4, '\t');
        let sort = parse_sort(f.next()?);
        let score = f.next()?.parse().ok().filter(|s: &f32| s.is_finite() && *s >= 0.0)?;
        Some(Folder { sort, score, day: f.next()?.parse().ok()?, path: f.next()?.to_string() })
    }).collect()
}

fn format(v: &[Folder]) -> String {
    v.iter().map(|f| {
        let sort = f.sort.map_or_else(|| "-".to_string(), |(c, a)| format!("{c} {}", a as u8));
        format!("{sort}\t{:.3}\t{}\t{}\n", f.score, f.day, f.path)
    }).collect()
}

fn find<'a>(v: &'a [Folder], path: &str) -> Option<&'a Folder> { v.iter().find(|f| same_path(&f.path, path)) }

fn entry<'a>(v: &'a mut Vec<Folder>, path: &str, today: u32) -> &'a mut Folder {
    let i = v.iter().position(|f| same_path(&f.path, path)).unwrap_or_else(|| {
        v.push(Folder { sort: None, score: 0.0, day: today, path: path.to_string() });
        v.len() - 1
    });
    &mut v[i]
}

/// One point per visit, halved every month: the least used folders are forgotten first.
fn visit(v: &mut Vec<Folder>, path: &str, today: u32) {
    let f = entry(v, path, today);
    (f.score, f.day) = (f.score_on(today) + 1.0, today);
    while v.iter().filter(|f| f.sort.is_none()).count() > LIMIT {
        let least = v.iter().enumerate().filter(|(_, f)| f.sort.is_none() && !same_path(&f.path, path))
            .min_by(|a, b| a.1.score_on(today).total_cmp(&b.1.score_on(today))).map(|(i, _)| i);
        let Some(i) = least else { break };
        v.remove(i);
    }
}

fn file() -> PathBuf { place_file().with_file_name("folders.txt") }

fn today() -> u32 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as u32) }

/// None = the file is there but cannot be read now: it must not be replaced by an empty one.
fn read() -> Option<Vec<Folder>> {
    match fs::read(file()) {
        Ok(b) => Some(parse(&String::from_utf8_lossy(&b))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

/// Reads the file again before each change: other windows write it too.
fn change(edit: impl FnOnce(&mut Vec<Folder>)) {
    let Some(mut v) = read() else { return };
    edit(&mut v);
    let f = file();
    let tmp = f.with_file_name(format!("folders.{}.tmp", std::process::id()));
    let _ = fs::create_dir_all(f.parent().unwrap_or(&f));
    if fs::write(&tmp, format(&v)).and_then(|_| fs::rename(&tmp, &f)).is_err() { let _ = fs::remove_file(&tmp); }
}

/// The order `dir` is shown in, (column, ascending): the one picked there, else Downloads newest first and the rest by name.
pub(super) fn sort_of(dir: &Path) -> (usize, bool) {
    read().and_then(|v| find(&v, &dir.to_string_lossy())?.sort).unwrap_or(if is_downloads(dir) { (1, false) } else { (0, true) })
}

/// The user picked the order shown now for `dir`.
pub(super) fn remember_sort(dir: &Path) {
    let sort = (SORT_COL.load(Relaxed), SORT_ASC.load(Relaxed));
    change(|v| entry(v, &dir.to_string_lossy(), today()).sort = Some(sort));
}

/// `dir` was opened.
pub(super) fn visited(dir: &Path) {
    if !this_pc(dir) { change(|v| visit(v, &dir.to_string_lossy(), today())); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_keeps_sort_and_visits() {
        let mut v = Vec::new();
        visit(&mut v, r"C:\Users\me\Downloads", 100);
        entry(&mut v, r"c:\users\me\downloads\", 100).sort = Some((1, false));
        visit(&mut v, r"D:\a b", 100);
        assert_eq!(v.len(), 2, "one entry whatever the case and the last backslash");
        assert_eq!(format(&v), "1 0\t1.000\t100\tC:\\Users\\me\\Downloads\n-\t1.000\t100\tD:\\a b\n");
        assert_eq!(parse(&format(&v)), v);
        assert_eq!(parse("junk\n9 1\tx\t1\tC:\\\n-\tNaN\t1\tC:\\\n-\t1\t2\n"), []);
    }

    #[test]
    fn old_visits_count_less() {
        let mut v = Vec::new();
        for _ in 0..4 { visit(&mut v, "old", 0); }
        for _ in 0..3 { visit(&mut v, "new", 60); }
        assert_eq!(find(&v, "old").unwrap().score_on(60), 1.0);
        assert_eq!(find(&v, "new").unwrap().score_on(60), 3.0);
    }

    #[test]
    fn rarely_used_folders_are_forgotten_but_not_a_picked_sort() {
        let mut v = Vec::new();
        visit(&mut v, "sorted", 0);
        entry(&mut v, "sorted", 0).sort = Some((3, false));
        for _ in 0..2 { visit(&mut v, "often", 0); }
        for i in 0..LIMIT + 5 { visit(&mut v, &i.to_string(), 0); }
        assert_eq!(v.len(), LIMIT + 1);
        assert!(find(&v, "sorted").is_some() && find(&v, "often").is_some() && find(&v, "0").is_none());
        assert!(find(&v, &(LIMIT + 4).to_string()).is_some(), "the folder just opened stays");
    }
}
