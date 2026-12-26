//! The shut-down box behind Alt+F4 on the desktop (#189). Explorer shows one there, so our desktop shows its own:
//! Windows' task dialog (keyboard, screen reader, high contrast and DPI come with it) with one command link per action.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::{task_dialog::{choose, FIRST_ID}, w};
use std::{ptr, sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst}};
use winrust_common::{power::Action, t};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{HWND_TOPMOST, MB_ICONWARNING, MessageBoxW, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos},
};

static OPEN: AtomicBool = AtomicBool::new(false); // one box at a time
static BOX: AtomicIsize = AtomicIsize::new(0); // its window while it is on screen

/// Top to bottom. The first one has the focus, like in Explorer's box: Alt+F4, Enter shuts down.
const ACTIONS: [Action; 4] = [Action::ShutDown, Action::Restart, Action::Sleep, Action::SignOut];

fn action_of(id: i32) -> Option<Action> {
    usize::try_from(id - FIRST_ID).ok().and_then(|i| ACTIONS.get(i)).copied()
}

/// `&` marks the key that picks the line.
fn label(a: Action) -> &'static str {
    match a {
        Action::ShutDown => t!("&Завершение работы", "&Shut down", ja: "シャットダウン(&U)", pt: "&Desligar", zh: "关机(&U)", es: "&Apagar", de: "&Herunterfahren", fr: "&Arrêter", tr: "&Bilgisayarı kapat", tw: "關機(&U)", uk: "&Завершення роботи"),
        Action::Restart => t!("&Перезагрузка", "&Restart", ja: "再起動(&R)", pt: "&Reiniciar", zh: "重启(&R)", es: "&Reiniciar", de: "&Neu starten", fr: "&Redémarrer", tr: "&Yeniden başlat", tw: "重新啟動(&R)", uk: "&Перезавантаження"),
        Action::Sleep => t!("&Сон", "S&leep", ja: "スリープ(&S)", pt: "&Suspender", zh: "睡眠(&S)", es: "&Suspender", de: "&Energie sparen", fr: "Mi&se en veille", tr: "&Uyku", tw: "睡眠(&S)", uk: "&Сон"),
        Action::SignOut => t!("&Выйти из системы", "Sign &out", ja: "サインアウト(&O)", pt: "S&air", zh: "注销(&O)", es: "Cerrar s&esión", de: "&Abmelden", fr: "Se dé&connecter", tr: "&Oturumu kapat", tw: "登出(&O)", uk: "&Вийти із системи"),
    }
}

const CREATED: u32 = 0; // TDN_CREATED
const DESTROYED: u32 = 5; // TDN_DESTROYED

/// The box has no owner (the desktop must stay at the bottom), so it is brought above the other windows itself.
unsafe extern "system" fn on_event(h: HWND, event: u32, _: WPARAM, _: LPARAM, _: isize) -> i32 {
    match event {
        CREATED => {
            BOX.store(h as isize, SeqCst);
            SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            SetForegroundWindow(h);
        }
        DESTROYED => BOX.store(0, SeqCst),
        _ => {}
    }
    0 // S_OK
}

/// Shows the box and waits. Ok(None): cancelled.
fn show() -> Result<Option<Action>, String> {
    let title = t!("Завершение работы Windows", "Shut Down Windows", ja: "Windows のシャットダウン", pt: "Desligar o Windows", zh: "关闭 Windows", es: "Apagar Windows", de: "Windows herunterfahren", fr: "Arrêter Windows", tr: "Windows'u Kapat", tw: "關閉 Windows", uk: "Завершення роботи Windows");
    let heading = t!("Что должен сделать компьютер?", "What do you want the computer to do?", ja: "コンピューターの操作を選んでください", pt: "O que você deseja que o computador faça?", zh: "希望计算机做什么？", es: "¿Qué quieres que haga el equipo?", de: "Was soll der Computer tun?", fr: "Que voulez-vous faire avec l’ordinateur ?", tr: "Bilgisayar ne yapsın?", tw: "您要電腦執行什麼動作？", uk: "Що має зробити комп'ютер?");
    let (picked, _) = choose(ptr::null_mut(), title, heading, "", &ACTIONS.map(label), None, Some(on_event))?;
    Ok(action_of(picked))
}

/// Opens the box, or brings the open one to the front. Returns at once: the box has its own thread, so the desktop keeps
/// working and Sleep (which returns only after wake-up) blocks nothing.
pub fn ask() {
    if OPEN.swap(true, SeqCst) {
        let h = BOX.load(SeqCst) as HWND;
        if !h.is_null() {
            unsafe { SetForegroundWindow(h) };
        }
        return;
    }
    std::thread::spawn(|| {
        let picked = show();
        OPEN.store(false, SeqCst); // before the action: after a sleep the box must open again at once
        let done = picked.and_then(|a| a.map_or(Ok(()), |a| a.run().map_err(|e| e.to_string())));
        if let Err(e) = done {
            let text = w(&format!("{}\n{e}", t!("Не получилось.", "That did not work.", ja: "操作できませんでした。", pt: "Não foi possível concluir.", zh: "操作失败。", es: "No funcionó.", de: "Das hat nicht funktioniert.", fr: "Cette opération a échoué.", tr: "İşe yaramadı.", tw: "操作失敗。", uk: "Не вдалося.")));
            unsafe { MessageBoxW(ptr::null_mut(), text.as_ptr(), w("WinRust").as_ptr(), MB_ICONWARNING) };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_ids_map_back_to_actions() {
        for (a, id) in ACTIONS.into_iter().zip(FIRST_ID..) {
            assert_eq!(action_of(id), Some(a));
        }
        assert_eq!(action_of(2), None); // IDCANCEL: Esc, Alt+F4, Cancel
        assert_eq!(action_of(0), None);
        assert_eq!(action_of(FIRST_ID + ACTIONS.len() as i32), None);
    }

    #[test]
    fn every_line_has_its_own_key() {
        let keys: std::collections::HashSet<_> = ACTIONS.into_iter().filter_map(|a| label(a).split_once('&')?.1.chars().next()).flat_map(char::to_lowercase).collect();
        assert_eq!(keys.len(), ACTIONS.len());
    }
}
