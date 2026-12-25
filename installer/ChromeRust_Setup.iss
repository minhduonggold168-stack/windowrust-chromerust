; Chrome Rust per-user installer (Inno Setup 6)
#define AppName "Chrome Rust"
#define AppVersion "1.0.0"
#define AppPublisher "WinRust Contributors"
#define AppExeName "chrome-rust.exe"

[Setup]
AppId={{C94B72D1-3422-4A93-A03E-86712E531F04}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={localappdata}\Programs\ChromeRust
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
OutputDir=..\release
OutputBaseFilename=ChromeRust_Setup_Inno
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#AppExeName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "..\release\chrome-rust.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\release\README_CHIA_SE_CHROME_RUST.txt"; DestDir: "{app}"; Flags: ignoreversion

[Dirs]
Name: "{app}\bin"

[Icons]
Name: "{group}\Chrome Rust"; Filename: "{app}\{#AppExeName}"
Name: "{group}\Gỡ cài đặt Chrome Rust"; Filename: "{uninstallexe}"
Name: "{userdesktop}\Chrome Rust"; Filename: "{app}\{#AppExeName}"

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Mở Chrome Rust"; Flags: nowait postinstall skipifsilent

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
    if MsgBox('Máy chưa có Microsoft Edge WebView2 Evergreen Runtime.' + #13#10 +
              'Bấm Yes để mở trang tải chính thức từ Microsoft.', mbConfirmation, MB_YESNO) = IDYES then
    begin
      ShellExec('open', 'https://go.microsoft.com/fwlink/p/?LinkId=2124703', '', '', SW_SHOWNORMAL, ewNoWait, ErrCode);
    end;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    DataDir := ExpandConstant('{localappdata}\chrome-rust');
    if DirExists(DataDir) then
    begin
      if MsgBox('Bạn có muốn xóa luôn dữ liệu duyệt web (cookie, lịch sử, dấu trang) tại ' + DataDir + '?', mbConfirmation, MB_YESNO) = IDYES then
        DelTree(DataDir, True, True, True);
    end;
  end;
end;
