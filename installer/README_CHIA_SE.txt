WinRust (Ban Per-User Sạch - Windows 10/11 x64)
================================================

1. Gioi thieu:
   - Bo ung dung WinRust gom: WinRust Explorer (rust-explorer), Task Manager (rtaskmgr-win32),
     PhotoView, WinTools, Rust Settings, Rust Shortcuts, Topbar, rs-shell va WinRust Launcher.
   - Cai dat rieng cho tai khoan hien tai tai: %LOCALAPPDATA%\Programs\WinRust\
   - KHONG can quyen Administrator (UAC), KHONG tu dong thay the Windows Explorer khi cai.

2. Luu y Windows SmartScreen:
   - File .exe chua ky so thuong mai (EV Code Signing) nen Windows SmartScreen co the canh bao.
   - Cach mo an toan: bam "More info" (Thong tin them) -> "Run anyway" (Van chay).
   - Khuyen nghi doi chieu ma SHA-256 cua WinRust_Setup.exe trong file SHA256SUMS.txt bang PowerShell:
     Get-FileHash .\WinRust_Setup.exe -Algorithm SHA256

3. Xu ly neu gap loi mo video 0x80040900:
   - Loi 0x80040900 thuong xay ra khi ung dung mac dinh Windows (Movies & TV / Media Player)
     bi thieu dang ky hoac chua chon trinh phat.
   - Trong WinRust Explorer, khi mo video loi se hien hop thoai voi 2 lua chon:
     * Yes (Co): mo bang trinh phat du phong (wintools player / wmplayer / vlc / mpv / ffplay).
     * No (Khong): mo hop thoai "Open With" de chon ung dung khac.
   - Co the dat trinh phat mac dinh du phong tai: %APPDATA%\WinRust\config.toml
     muc [explorer] -> video_player_fallback = "C:\\duong_dan\\mpv.exe" (hoac vlc.exe).

4. Thay Shell (tuy chon thu cong) & khoi phuc Explorer:
   - Trinh cai dat KHONG bao gio sua HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell.
   - Neu muon thu thay shell, hay mo "WinRust Launcher" va bam nut opt-in thu cong.
   - Bat ky luc nao cung co the bam nut "Khoi phuc Explorer mac dinh (1-click)" trong Launcher
     hoac shortcut "Khoi phuc Explorer mac dinh" trong Start Menu.

5. Go cai dat an toan:
   - Start Menu -> WinRust -> "Go cai dat WinRust" (hoac Settings -> Apps -> WinRust).
   - Trinh go cai dat tu dong khoi phuc explorer.exe truoc khi xoa ung dung, va giu nguyen
     du lieu ca nhan / cau hinh cua ban tai %APPDATA%\WinRust\.
