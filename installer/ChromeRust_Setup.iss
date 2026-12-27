; ChromeRust Standalone Per-User Wizard Installer (Inno Setup 6, v1.2.1)

#define AppName "ChromeRust"
#define AppVersion "1.2.1"
#define AppPublisher "WinRust Contributors"
#define AppExeName "chrome-rust.exe"

[Setup]
AppId={{C94B72D1-3422-4A93-A03E-86712E531F04}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} v{#AppVersion}
AppPublisher={#AppPublisher}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={localappdata}\Programs\ChromeRust
DefaultGroupName={#AppName}
DisableWelcomePage=no
DisableDirPage=no
DisableProgramGroupPage=yes
DisableReadyPage=no
DisableFinishedPage=no
OutputDir=..\release
OutputBaseFilename=ChromeRust_Setup
SetupIconFile=..\app.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\{#AppExeName}
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "vietnamese"; MessagesFile: "compiler:Default.isl"

[Messages]
SetupWindowTitle=Cài đặt %1
UninstallAppTitle=Gỡ cài đặt %1
UninstallAppFullTitle=Gỡ cài đặt %1
WelcomeLabel1=Chào mừng đến với trình cài đặt [name/ver]
WelcomeLabel2=Trình hướng dẫn này sẽ cài đặt trình duyệt [name/ver] (nhanh nhẹ, bảo vệ dữ liệu tải về, hỗ trợ phát video nội bộ) trên tài khoản hiện tại.%n%nBấm Tiếp tục để chọn thư mục và tùy chọn cài đặt.
ButtonNext=&Tiếp tục >
ButtonBack=< &Quay lại
ButtonCancel=&Hủy
ButtonInstall=&Cài đặt
ButtonFinish=&Hoàn tất
WizardSelectDir=Chọn thư mục cài đặt
SelectDirDesc=ChromeRust sẽ được cài đặt tại thư mục nào?
SelectDirLabel3=Trình cài đặt sẽ cài [name] vào thư mục người dùng sau (không yêu cầu quyền Admin):
WizardSelectTasks=Chọn tùy chọn cài đặt
SelectTasksDesc=Chọn các tùy chọn tích hợp cho ChromeRust:
SelectTasksLabel2=Các tùy chọn mặc định giúp bạn sử dụng và đặt làm trình duyệt chuẩn Windows thuận tiện:
WizardReady=Sẵn sàng cài đặt
ReadyLabel1=Trình cài đặt đã sẵn sàng cài [name] vào máy tính của bạn.
ReadyLabel2a=Bấm Cài đặt để giải nén và đăng ký trình duyệt trên Windows.
WizardInstalling=Đang cài đặt...
InstallingLabel=Vui lòng chờ trong khi ChromeRust được cài đặt.
FinishedHeadingLabel=Hoàn tất cài đặt [name]
FinishedLabelNoIcons=Đã cài đặt thành công [name] trên máy tính của bạn.
FinishedLabel=Đã cài đặt thành công [name]. Bấm Hoàn tất để mở trình duyệt ngay.
ClickFinish=Bấm Hoàn tất để thoát trình cài đặt.

[Tasks]
Name: "desktopicon"; Description: "Tạo shortcut Desktop & Start Menu (ChromeRust)"; GroupDescription: "Lối tắt:"
Name: "regbrowser"; Description: "Đăng ký ChromeRust làm trình duyệt chuẩn Windows (Default Apps)"; GroupDescription: "Tích hợp hệ thống:"

[Files]
Source: "..\release\chrome-rust.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\README_CHIA_SE_CHROME_RUST.txt"; DestDir: "{app}"; Flags: ignoreversion

[Dirs]
Name: "{app}\bin"

[Icons]
Name: "{group}\ChromeRust"; Filename: "{app}\{#AppExeName}"
Name: "{group}\Gỡ cài đặt ChromeRust"; Filename: "{uninstallexe}"
Name: "{userdesktop}\ChromeRust"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust"; ValueType: string; ValueName: ""; ValueData: "ChromeRust"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExeName},0"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "ChromeRust"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Trình duyệt nhanh nhẹ viết bằng Rust (ChromeRust)"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\{#AppExeName},0"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\Startmenu"; ValueType: string; ValueName: "StartMenuInternet"; ValueData: "ChromeRust"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "ChromeRustHTM"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "ChromeRustHTM"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "ChromeRustHTM"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "ChromeRustHTM"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\ChromeRust\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "ChromeRust"; ValueData: "Software\Clients\StartMenuInternet\ChromeRust\Capabilities"; Tasks: regbrowser; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\ChromeRustHTM"; ValueType: string; ValueName: ""; ValueData: "ChromeRust HTML Document"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\ChromeRustHTM"; ValueType: string; ValueName: "FriendlyTypeName"; ValueData: "ChromeRust Web Document"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\ChromeRustHTM\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExeName},0"; Tasks: regbrowser; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\ChromeRustHTM\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""; Tasks: regbrowser; Flags: uninsdeletekey

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Mở ChromeRust ngay bây giờ"; Flags: nowait postinstall skipifsilent runasoriginaluser

[Code]
function HasWebView2(): Boolean;
var
  Ver: String;
begin
  Result :=
    (RegQueryStringValue(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Ver) and (Ver <> '') and (Ver <> '0.0.0.0')) or
    (RegQueryStringValue(HKLM, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Ver) and (Ver <> '') and (Ver <> '0.0.0.0')) or
    (RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Ver) and (Ver <> '') and (Ver <> '0.0.0.0'));
end;

function InitializeSetup(): Boolean;
var
  ErrCode: Integer;
begin
  Result := True;
  if not HasWebView2() then
  begin
    if MsgBox('Máy chưa phát hiện Microsoft Edge WebView2 Evergreen Runtime (bắt buộc để chạy ChromeRust).' + #13#10 +
              'Bấm Yes để mở trang tải chính thức từ Microsoft, hoặc No để tiếp tục cài đặt.', mbConfirmation, MB_YESNO) = IDYES then
    begin
      ShellExec('open', 'https://go.microsoft.com/fwlink/p/?LinkId=2124703', '', '', SW_SHOWNORMAL, ewNoWait, ErrCode);
    end;
  end;
end;

procedure StopRunningChromeRust();
var
  Rc: Integer;
  OldFile, AppDir: String;
  FindRec: TFindRec;
begin
  Exec('taskkill.exe', '/F /IM chrome-rust.exe', '', SW_HIDE, ewWaitUntilTerminated, Rc);
  AppDir := ExpandConstant('{app}');
  OldFile := AppDir + '\chrome-rust.running.old';
  if FileExists(OldFile) then
    DeleteFile(OldFile);
  if FindFirst(AppDir + '\*.old', FindRec) then
  begin
    try
      repeat
        DeleteFile(AppDir + '\' + FindRec.Name);
      until not FindNext(FindRec);
    finally
      FindClose(FindRec);
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
    StopRunningChromeRust();
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    StopRunningChromeRust();
  end
  else if CurUninstallStep = usPostUninstall then
  begin
    DataDir := ExpandConstant('{localappdata}\chrome-rust');
    if DirExists(DataDir) and (not UninstallSilent) then
    begin
      if MsgBox('Bạn có muốn xóa luôn hồ sơ người dùng (cookie, lịch sử, dấu trang) tại:' + #13#10 +
                DataDir + '?' + #13#10 + #13#10 +
                'Chọn "No" để GIỮ LẠI dữ liệu duyệt web.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
    end;
  end;
end;
