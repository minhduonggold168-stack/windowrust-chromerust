; WinOS Rust v1.0.0 — Lightweight Pure macOS Desktop Wizard (Inno Setup 6)
; Never modifies HKLM\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell.
; Never disables/removes AppXSvc, ClipSVC, Microsoft.ZuneVideo, or Microsoft.ZuneMusic.

#define AppName "WinOS Rust"
#define AppVersion "1.0.1"
#define AppPublisher "WinOS Rust Contributors"
#define AppExeName "winos-launcher.exe"

[Setup]
AppId={{C94E7A12-3D58-4B9E-8F14-7A20D6E5B201}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} v{#AppVersion}
AppPublisher={#AppPublisher}
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={autopf}\WinOS Rust
DefaultGroupName={#AppName}
DisableWelcomePage=no
DisableDirPage=no
DisableProgramGroupPage=yes
DisableReadyPage=no
DisableFinishedPage=no
OutputDir=..\release
OutputBaseFilename=WinOS_Rust_Setup
SetupIconFile=..\app.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\{#AppExeName}
CloseApplications=yes
RestartApplications=no
UsedUserAreasWarning=no

[Languages]
Name: "vietnamese"; MessagesFile: "compiler:Default.isl"

[Messages]
SetupWindowTitle=Cài đặt %1
UninstallAppTitle=Gỡ cài đặt %1
UninstallAppFullTitle=Gỡ cài đặt %1
WelcomeLabel1=Chào mừng đến với [name/ver]
WelcomeLabel2=WinOS Rust là phiên bản siêu nhẹ thuần giao diện macOS (đã cắt >50%% mã nguồn thừa, gỡ hẳn WGPU/DwmFlush gây khựng, giới hạn 60 FPS mượt mà).%n%nCài đặt độc lập vào C:\Program Files\WinOS Rust — không đè lên bản WinRust gốc.
ButtonNext=&Tiếp tục >
ButtonBack=< &Quay lại
ButtonCancel=&Hủy
ButtonInstall=&Cài đặt
ButtonFinish=&Hoàn tất
WizardSelectDir=Chọn thư mục cài đặt
SelectDirDesc=WinOS Rust sẽ được cài đặt tại thư mục nào?
SelectDirLabel3=Trình cài đặt sẽ cài [name] vào thư mục hệ thống sau (ACL chuẩn Administrator/Users):
WizardSelectComponents=Chọn thành phần cài đặt
SelectComponentsDesc=Chọn các thành phần bạn muốn cài:
SelectComponentsLabel2=Tích chọn thành phần muốn cài. Mặc định gồm bộ lõi WinOS Rust và trình duyệt ChromeRust.
WizardSelectTasks=Chọn chế độ giao diện & tác vụ
SelectTasksDesc=Chọn cách kích hoạt WinOS Rust:
SelectTasksLabel2=Mặc định kích hoạt thuần giao diện macOS A-Z ngay sau khi cài:
WizardReady=Sẵn sàng cài đặt
ReadyLabel1=Sẵn sàng cài [name] vào máy tính của bạn.
ReadyLabel2a=Bấm Cài đặt để giải nén và áp dụng cấu hình WinOS Rust.
WizardInstalling=Đang cài đặt...
InstallingLabel=Vui lòng chờ trong khi WinOS Rust được cài đặt và tối ưu.
FinishedHeadingLabel=Hoàn tất cài đặt [name]
FinishedLabelNoIcons=Đã cài đặt thành công [name].
FinishedLabel=Đã cài đặt thành công [name]. Bấm Hoàn tất để khởi chạy ngay.
ClickFinish=Bấm Hoàn tất để thoát trình cài đặt.

[Types]
Name: "full"; Description: "Cài đầy đủ (Bộ lõi WinOS Rust + ChromeRust)"
Name: "coreonly"; Description: "Chỉ bộ lõi WinOS Rust"
Name: "custom"; Description: "Tùy chỉnh"; Flags: iscustom

[Components]
Name: "core"; Description: "Bộ lõi WinOS Rust (topbar macOS Dock, rs-shell, rust-explorer, rtaskmgr-win32, rust-shortcuts, Control Center)"; Types: full coreonly custom; Flags: fixed
Name: "chromerust"; Description: "Cài kèm trình duyệt ChromeRust (đã sửa lỗi tải/xem video)"; Types: full

[Tasks]
Name: "mode_az"; Description: "Thuần giao diện macOS WinOS Rust (A-Z, chỉ đổi HKCU Winlogon\Shell — mặc định)"; GroupDescription: "Chế độ kích hoạt giao diện:"; Flags: exclusive
Name: "mode_overlay"; Description: "Chế độ Overlay an toàn (Giữ Taskbar Windows)"; GroupDescription: "Chế độ kích hoạt giao diện:"; Flags: exclusive unchecked
Name: "integrate_tools"; Description: "Tích hợp Rust Task Manager (IFEO/\WinOS_TaskMgr) & mở thư mục bằng Rust Explorer (HKCU)"; GroupDescription: "Tích hợp hệ thống:"
Name: "desktopicon"; Description: "Tạo biểu tượng trên Desktop & Start Menu"; GroupDescription: "Lối tắt:"

[Files]
Source: "..\release\WinOS_Uninstall.exe"; DestDir: "{tmp}"; Flags: dontcopy
Source: "..\release\topbar.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\rs-shell.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\rust-explorer.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\rtaskmgr-win32.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\rust-shortcuts.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\rust-settings.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\winos-launcher.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\WinOS_Uninstall.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\release\config.example.toml"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "D:\winrust\WinRust\release\chrome-rust.exe"; DestDir: "{app}\chrome-rust"; Components: chromerust; Flags: ignoreversion
Source: "D:\winrust\WinRust\release\README_CHIA_SE_CHROME_RUST.txt"; DestDir: "{app}\chrome-rust"; Components: chromerust; Flags: ignoreversion

[Dirs]
Name: "{app}\chrome-rust\bin"; Components: chromerust

[Icons]
Name: "{group}\WinOS Rust Control Center"; Filename: "{app}\winos-launcher.exe"; Components: core
Name: "{group}\Topbar (macOS Dock)"; Filename: "{app}\topbar.exe"; Components: core
Name: "{group}\Rust Explorer"; Filename: "{app}\rust-explorer.exe"; Components: core
Name: "{group}\Rust Task Manager"; Filename: "{app}\rtaskmgr-win32.exe"; Components: core
Name: "{group}\WinOS Settings"; Filename: "{app}\rust-settings.exe"; Components: core
Name: "{group}\Rust Shortcuts"; Filename: "{app}\rust-shortcuts.exe"; Components: core
Name: "{group}\ChromeRust"; Filename: "{app}\chrome-rust\chrome-rust.exe"; Components: chromerust
Name: "{group}\Khôi phục Windows Explorer"; Filename: "{app}\winos-launcher.exe"; Parameters: "--restore-explorer"; Components: core
Name: "{group}\Gỡ cài đặt WinOS Rust"; Filename: "{uninstallexe}"; Components: core
Name: "{commondesktop}\WinOS Rust Control Center"; Filename: "{app}\winos-launcher.exe"; Components: core; Tasks: desktopicon
Name: "{commondesktop}\Rust Explorer"; Filename: "{app}\rust-explorer.exe"; Components: core; Tasks: desktopicon
Name: "{commondesktop}\ChromeRust"; Filename: "{app}\chrome-rust\chrome-rust.exe"; Components: chromerust; Tasks: desktopicon

[Registry]
; Chế độ A-Z: chỉ sửa HKCU Winlogon\Shell cho user hiện tại (tuyệt đối không chạm HKLM Winlogon)
Root: HKCU; Subkey: "Software\Microsoft\Windows NT\CurrentVersion\Winlogon"; ValueType: string; ValueName: "Shell"; ValueData: "{app}\rs-shell.exe"; Tasks: mode_az
Root: HKCU; Subkey: "Software\WinOSRust"; ValueType: dword; ValueName: "KeepTaskbar"; ValueData: "0"; Tasks: mode_az; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WinOSShortcuts"; ValueData: """{app}\rust-shortcuts.exe"" --background"; Tasks: mode_az; Flags: uninsdeletevalue

; Chế độ Overlay an toàn: giữ nguyên explorer.exe và Windows Taskbar
Root: HKCU; Subkey: "Software\WinOSRust"; ValueType: dword; ValueName: "KeepTaskbar"; ValueData: "1"; Tasks: mode_overlay; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WinOSShortcuts"; ValueData: """{app}\rust-shortcuts.exe"" --background"; Tasks: mode_overlay; Flags: uninsdeletevalue

; Đăng ký ChromeRust trong Default Apps (HKCU only khi cài kèm ChromeRust)
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust"; ValueType: string; ValueName: ""; ValueData: "ChromeRust"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\chrome-rust\chrome-rust.exe,0"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "ChromeRust"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Trình duyệt nhanh nhẹ viết bằng Rust (WinOS Rust)"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\chrome-rust\chrome-rust.exe,0"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\Startmenu"; ValueType: string; ValueName: "StartMenuInternet"; ValueData: "ChromeRust"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "ChromeRustHTML"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "ChromeRustHTML"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "ChromeRustHTML"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "ChromeRustHTML"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\chrome-rust\chrome-rust.exe"" ""%1"""; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "ChromeRust"; ValueData: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities"; Components: chromerust; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\ChromeRustHTML"; ValueType: string; ValueName: ""; ValueData: "ChromeRust HTML Document"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\ChromeRustHTML\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\chrome-rust\chrome-rust.exe,0"; Components: chromerust; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\ChromeRustHTML\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\chrome-rust\chrome-rust.exe"" ""%1"""; Components: chromerust; Flags: uninsdeletekey

[Run]
Filename: "{app}\rs-shell.exe"; Parameters: "--live-switch"; Description: "Khởi chạy giao diện macOS WinOS Rust ngay bây giờ"; Tasks: mode_az; Flags: nowait postinstall skipifsilent runasoriginaluser
Filename: "{app}\winos-launcher.exe"; Parameters: "--overlay-start"; Description: "Khởi chạy WinOS Rust Overlay ngay bây giờ"; Tasks: mode_overlay; Flags: nowait postinstall skipifsilent runasoriginaluser

[Code]
const
  HKCU_WINLOGON_SUBKEY = 'Software\Microsoft\Windows NT\CurrentVersion\Winlogon';
  HKCU_RUN_SUBKEY = 'Software\Microsoft\Windows\CurrentVersion\Run';

function IsWinOSShell(const Val: String): Boolean;
var
  Low: String;
begin
  Low := Lowercase(Trim(Val));
  Result := (Pos('rs-shell', Low) > 0) or (Pos('winos', Low) > 0);
end;

procedure BackupOrRestoreUserShell();
var
  CurShell, PrevShell, BackupDir, BackupFile: String;
  PrevAnsi: AnsiString;
begin
  BackupDir := ExpandConstant('{userappdata}\WinOSRust');
  BackupFile := BackupDir + '\shell_backup.txt';
  if WizardIsTaskSelected('mode_az') then
  begin
    if not RegQueryStringValue(HKCU, HKCU_WINLOGON_SUBKEY, 'Shell', CurShell) then
      CurShell := '';
    if not FileExists(BackupFile) then
    begin
      ForceDirectories(BackupDir);
      if (Trim(CurShell) = '') or IsWinOSShell(CurShell) then
        PrevAnsi := 'explorer.exe'
      else
        PrevAnsi := Trim(CurShell);
      SaveStringToFile(BackupFile, PrevAnsi, False);
    end;
  end
  else if RegQueryStringValue(HKCU, HKCU_WINLOGON_SUBKEY, 'Shell', CurShell) and IsWinOSShell(CurShell) then
  begin
    if FileExists(BackupFile) and LoadStringFromFile(BackupFile, PrevAnsi) then
    begin
      PrevShell := Trim(PrevAnsi);
      if (PrevShell = '') or (CompareText(PrevShell, 'explorer.exe') = 0) or IsWinOSShell(PrevShell) then
        RegDeleteValue(HKCU, HKCU_WINLOGON_SUBKEY, 'Shell')
      else
        RegWriteStringValue(HKCU, HKCU_WINLOGON_SUBKEY, 'Shell', PrevShell);
    end
    else
      RegDeleteValue(HKCU, HKCU_WINLOGON_SUBKEY, 'Shell');
    DeleteFile(BackupFile);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Rc: Integer;
  HelperExe, TargetDir, ConfigParams, UserCfgDir, UserCfgFile, ExampleCfg: String;
begin
  if CurStep = ssInstall then
  begin
    BackupOrRestoreUserShell();
    RegDeleteValue(HKCU, HKCU_RUN_SUBKEY, 'WinOSLauncher');
    RegDeleteValue(HKCU, HKCU_RUN_SUBKEY, 'WinOSTopbar');
    ExtractTemporaryFile('WinOS_Uninstall.exe');
    HelperExe := ExpandConstant('{tmp}\WinOS_Uninstall.exe');
    TargetDir := ExpandConstant('{app}');
    Exec(HelperExe, '--prepare-install --silent --dir "' + TargetDir + '"', '', SW_HIDE, ewWaitUntilTerminated, Rc);
  end
  else if CurStep = ssPostInstall then
  begin
    HelperExe := ExpandConstant('{app}\WinOS_Uninstall.exe');
    TargetDir := ExpandConstant('{app}');
    if FileExists(HelperExe) then
    begin
      ConfigParams := '--configure-install --silent --dir "' + TargetDir + '" --oxid';
      if WizardIsTaskSelected('integrate_tools') then
        ConfigParams := ConfigParams + ' --integrate-tools';
      if WizardIsTaskSelected('mode_az') then
        ConfigParams := ConfigParams + ' --mode-az'
      else
        ConfigParams := ConfigParams + ' --mode-overlay';
      Exec(HelperExe, ConfigParams, '', SW_HIDE, ewWaitUntilTerminated, Rc);
    end;
    UserCfgDir := ExpandConstant('{userappdata}\WinOSRust');
    UserCfgFile := UserCfgDir + '\config.toml';
    ExampleCfg := TargetDir + '\config.example.toml';
    if (not FileExists(UserCfgFile)) and FileExists(ExampleCfg) then
    begin
      ForceDirectories(UserCfgDir);
      CopyFile(ExampleCfg, UserCfgFile, False);
    end;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Rc: Integer;
  HelperExe, UserCfgDir, LocalDir: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    HelperExe := ExpandConstant('{app}\WinOS_Uninstall.exe');
    if FileExists(HelperExe) then
      Exec(HelperExe, '--prepare-uninstall --silent', '', SW_HIDE, ewWaitUntilTerminated, Rc);
  end
  else if CurUninstallStep = usPostUninstall then
  begin
    UserCfgDir := ExpandConstant('{userappdata}\WinOSRust');
    LocalDir := ExpandConstant('{localappdata}\WinOSRust');
    if (DirExists(UserCfgDir) or DirExists(LocalDir)) and (not UninstallSilent) then
    begin
      if MsgBox('Bạn có muốn xóa luôn cấu hình cá nhân WinOS Rust (%APPDATA%\WinOSRust & %LOCALAPPDATA%\WinOSRust)?' + #13#10 +
                'Chọn "No" để GIỮ LẠI dữ liệu cá nhân.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      begin
        if DirExists(UserCfgDir) then DelTree(UserCfgDir, True, True, True);
        if DirExists(LocalDir) then DelTree(LocalDir, True, True, True);
      end;
    end;
  end;
end;
