//! Stubbed in WinOS Rust.
#[derive(Default, Clone, PartialEq, Debug)]
pub(crate) struct Cfg {
    pub folder: String,
    pub name: String,
    pub url: String,
    pub method: String,
    pub body: String,
    pub file_field: String,
    pub fields: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub template: String,
    pub link: String,
}

pub(crate) const DEFAULT_NAME: &str = "Screenshot %Y-%m-%d %H-%M-%S";
pub(crate) const ALT: u32 = 1;
pub(crate) const CTRL: u32 = 2;
pub(crate) const SHIFT: u32 = 4;
pub(crate) const WIN: u32 = 8;

pub(crate) fn parse(_text: &str) -> Cfg { Cfg::default() }
pub(crate) fn to_shortcut(_legacy: u32) -> winrust_common::shortcuts::Shortcut {
    winrust_common::shortcuts::NONE
}
pub(crate) fn hotkey_allowed(_mods: u32, _vk: u32) -> bool { false }
pub(crate) fn with_line(text: &str, _key: &str, _val: &str) -> String { text.to_string() }
pub(crate) fn file_name(_tpl: &str) -> String { String::new() }
pub(crate) fn upload(_cfg: &Cfg, _path: &str) -> Result<String, String> { Err(String::new()) }
