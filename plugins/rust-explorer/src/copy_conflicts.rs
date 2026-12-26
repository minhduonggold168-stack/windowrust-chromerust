//! Decide file-name conflicts before submitting the batch. Windows still confirms replacements and late conflicts.
use super::*;

pub(super) fn regular(m: &fs::Metadata) -> bool {
    m.is_file() && m.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT == 0
}

pub(super) fn local(from: &[PathBuf], to: &Path) -> Option<Vec<bool>> {
    let mut taken = Vec::with_capacity(from.len());
    for p in from {
        let name = p.file_name()?;
        if !p.is_absolute() || !regular(&fs::symlink_metadata(p).ok()?) { return None; } // e.g. a folder merge is the Shell's decision
        let dst = to.join(name);
        taken.push(match fs::symlink_metadata(&dst) {
            Ok(m) if regular(&m) && !jobs::is_itself(p, &dst) => true,
            Ok(_) => return None,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return None,
        });
    }
    Some(taken)
}

/// Return the indexes to copy in source order. None aborts the whole batch, not just the current file.
pub(super) fn select(taken: &[bool], mut ask: impl FnMut(usize) -> Result<Option<(bool, bool)>, String>) -> Result<Option<Vec<usize>>, String> {
    let mut all = None;
    let mut keep = Vec::new();
    for (i, &clash) in taken.iter().enumerate() {
        if clash && !match all {
            Some(copy) => copy,
            None => {
                let Some((copy, remaining)) = ask(i)? else { return Ok(None) };
                if remaining { all = Some(copy); }
                copy
            }
        } { continue; }
        keep.push(i);
    }
    Ok(Some(keep))
}

pub(super) fn prompt(h: HWND, paths: &[PathBuf], dir: &Path, taken: &[bool]) -> Result<Option<Vec<usize>>, String> {
    select(taken, |i| {
        let p = &paths[i];
        ask(h, p, &dir.join(p.file_name().expect("preflight requires file names")))
    })
}

fn ask(h: HWND, source: &Path, target: &Path) -> Result<Option<(bool, bool)>, String> {
    let labels = [
        t!("Пропустить", "Skip", ja: "スキップ", pt: "Ignorar", zh: "跳过", cs: "Přeskočit", es: "Omitir", de: "Überspringen", fr: "Ignorer", tr: "Atla", tw: "略過", ko: "건너뛰기", uk: "Пропустити"),
        t!("Заменить", "Replace", ja: "置き換える", pt: "Substituir", zh: "替换", cs: "Nahradit", es: "Reemplazar", de: "Ersetzen", fr: "Remplacer", tr: "Değiştir", tw: "取代", ko: "바꾸기", uk: "Замінити"),
    ];
    let verify = t!("Применить ко всем оставшимся конфликтам", "Apply to all remaining conflicts", ja: "残りの競合すべてに適用", pt: "Aplicar a todos os conflitos restantes", zh: "应用于所有剩余冲突", cs: "Použít pro všechny zbývající konflikty", es: "Aplicar a todos los conflictos restantes", de: "Auf alle verbleibenden Konflikte anwenden", fr: "Appliquer à tous les conflits restants", tr: "Kalan tüm çakışmalara uygula", tw: "套用至所有剩餘衝突", ko: "남은 모든 충돌에 적용", uk: "Застосувати до всіх решти конфліктів");
    let title = t!("Файл уже существует", "File already exists", ja: "ファイルは既に存在します", pt: "O arquivo já existe", zh: "文件已存在", cs: "Soubor již existuje", es: "El archivo ya existe", de: "Datei ist bereits vorhanden", fr: "Le fichier existe déjà", tr: "Dosya zaten var", tw: "檔案已存在", ko: "파일이 이미 있습니다", uk: "Файл уже існує");
    let info = format!("{}\n→ {}", source.display(), target.display());
    let (id, all) = task_dialog::choose(h, "WinRust Explorer", title, &info, &labels, Some(verify), None)?;
    Ok((id - task_dialog::FIRST_ID).try_into().ok().and_then(|i: usize| [false, true].get(i).copied()).map(|copy| (copy, all)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_every_decision_before_copying_any_file() {
        // The same flat fixture through the filesystem and Shell folder paths. No global clipboard or explorer window.
        let base = env::temp_dir().join(format!("winrust-copy-conflicts-{}", std::process::id()));
        fs::create_dir(&base).unwrap(); // never reuse or clear a directory from a prior run
        let dest = base.join("Destination");
        fs::create_dir(&dest).unwrap();
        let files = [base.join("cover.txt"), base.join("cover.log")];
        for p in &files { fs::write(p, "new").unwrap(); }
        let old = dest.join("cover.log");
        fs::write(&old, "old").unwrap();
        let flags = local(&files, &dest);
        let shell = sh::test_provider_conflicts(&dest, &files);
        let unknown = local(&[files[1].clone(), base.join("missing")], &dest);
        let old_bytes = fs::read(&old).unwrap();
        for p in files.iter().chain([&old]) { fs::remove_file(p).unwrap(); }
        fs::remove_dir(&dest).unwrap();
        fs::remove_dir(&base).unwrap();
        assert_eq!(flags, Some(vec![false, true]));
        assert_eq!(shell, flags);
        assert_eq!(unknown, None); // unavailable source must defer, not prompt about the partial set
        assert_eq!(old_bytes, b"old");
        let taken = [false, true, true, false, true];
        for (choice, expected) in [(false, vec![0, 3]), (true, vec![0, 1, 2, 3, 4])] {
            assert_eq!(select(&taken, |i| { assert_eq!(i, 1); Ok(Some((choice, true))) }).unwrap(), Some(expected));
        }
        assert_eq!(select(&taken, |i| Ok(Some((i == 2, false)))).unwrap(), Some(vec![0, 2, 3]));
        assert_eq!(select(&taken, |i| Ok((i != 4).then_some((true, false)))).unwrap(), None);
    }
}