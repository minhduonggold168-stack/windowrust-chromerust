; WinRust installer (Inno Setup 6, synchronized with WinRust 1.2.2 in C:\Program Files\WinRust)
; Never modifies HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell on install.
; Separate AppIds & install directories:
;   - WinRust:    {{8F64D4A2-7B11-4F2F-9D5E-5582F9C1A701}} -> {autopf}\WinRust
;   - ChromeRust: {{C94B72D1-3422-4A93-A03E-86712E531F04}} -> {localappdata}\Programs\ChromeRust
;   - WinOS Rust: {{C94E7A12-3D58-4B9E-8F14-7A20D6E5B201}} (standalone repo D:\winrust\WinOS-Rust)

#define AppName "WinRust"
#define AppVersion "1.2.2"
#define AppPublisher "WinRust Contributors"
#define AppExeName "winrust-launcher.exe"

[Setup]
AppId={{8F64D4A2-7B11-4F2F-9D5E-5582F9C1A701}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} v{#AppVersion}
AppPublisher={#AppPublisher}
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={autopf}\WinRust
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
OutputDir=..\release
OutputBaseFilename=WinRust_Setup
SetupIconFile=..\app.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\{#AppExeName}
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Types]
Name: "compact"; Description: "WinRust thuần (mặc định — không kèm Topbar/rs-shell)"
Name: "full"; Description: "Đầy đủ (WinRust + tùy chọn WinOS UI)"
Name: "custom"; Description: "Tùy chỉnh"; Flags: iscustom

[Components]
Name: "core"; Description: "Bộ công cụ WinRust cốt lõi (Explorer, TaskMgr, PhotoView, Shortcuts, Settings, WinTools, Launcher)"; Types: compact full custom; Flags: fixed
Name: "winos_ui"; Description: "Tùy chọn giao diện WinOS (topbar.exe, rs-shell.exe — tắt mặc định)"; Types: full

[Files]
Source: "..\release\rust-explorer.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\rtaskmgr-win32.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\photoview.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\rust-shortcuts.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\rust-settings.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\wintools.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\winrust-launcher.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\config.example.toml"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\README_CHIA_SE.txt"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\topbar.exe"; DestDir: "{app}"; Components: winos_ui; Flags: ignoreversion
Source: "..\release\rs-shell.exe"; DestDir: "{app}"; Components: winos_ui; Flags: ignoreversion

[Icons]
Name: "{group}\WinRust Launcher"; Filename: "{app}\winrust-launcher.exe"; Components: core
Name: "{group}\WinRust Explorer"; Filename: "{app}\rust-explorer.exe"; Components: core
Name: "{group}\WinRust Task Manager"; Filename: "{app}\rtaskmgr-win32.exe"; Components: core
Name: "{group}\Khôi phục Explorer mặc định"; Filename: "{app}\winrust-launcher.exe"; Parameters: "--restore-explorer"; Components: core
Name: "{group}\Gỡ cài đặt WinRust"; Filename: "{uninstallexe}"; Components: core

[Run]
Filename: "{app}\winrust-launcher.exe"; Description: "Mở WinRust Launcher"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{app}\winrust-launcher.exe"; Parameters: "--restore-explorer"; Flags: runhidden; RunOnceId: "RestoreExplorer"
