; WinRust per-user installer (Inno Setup 6)
; Never modifies HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell on install.

#define AppName "WinRust"
#define AppVersion "1.0.0"
#define AppPublisher "WinRust Contributors"
#define AppExeName "winrust-launcher.exe"

[Setup]
AppId={{8F64D4A2-7B11-4F2F-9D5E-5582F9C1A701}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={localappdata}\Programs\WinRust
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
OutputDir=..\release
OutputBaseFilename=WinRust_Setup_Inno
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#AppExeName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "..\release\rust-explorer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\rtaskmgr-win32.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\photoview.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\rust-shortcuts.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\rust-settings.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\wintools.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\topbar.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\rs-shell.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\winrust-launcher.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\config.example.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\README_CHIA_SE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\WinRust Launcher"; Filename: "{app}\winrust-launcher.exe"
Name: "{group}\WinRust Explorer"; Filename: "{app}\rust-explorer.exe"
Name: "{group}\WinRust Task Manager"; Filename: "{app}\rtaskmgr-win32.exe"
Name: "{group}\Khôi phục Explorer mặc định"; Filename: "{app}\winrust-launcher.exe"; Parameters: "--restore-explorer"
Name: "{group}\Gỡ cài đặt WinRust"; Filename: "{uninstallexe}"

[Run]
Filename: "{app}\winrust-launcher.exe"; Description: "Mở WinRust Launcher"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\winrust-launcher.exe"; Parameters: "--restore-explorer"; Flags: runhidden; RunOnceId: "RestoreExplorer"
