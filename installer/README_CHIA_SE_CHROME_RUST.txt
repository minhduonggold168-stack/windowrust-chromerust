Chrome Rust (Ban Per-User Sach - Windows 10/11 x64)
===================================================

1. Cai dat:
   - Chay ChromeRust_Setup.exe (khong can quyen Administrator / UAC).
   - Cai dat tai: %LOCALAPPDATA%\Programs\ChromeRust\
   - Du lieu trinh duyet (profile WebView2, lich su, dau trang, cai dat) luu tai:
     %LOCALAPPDATA%\chrome-rust\ (WebView2 tai %LOCALAPPDATA%\chrome-rust\webview2\).

2. Luu y Windows SmartScreen & SHA-256:
   - File .exe chua ky so EV nen SmartScreen co the canh bao.
   - Bam "More info" -> "Run anyway". Co the kiem tra SHA-256 bang PowerShell:
     Get-FileHash .\ChromeRust_Setup.exe -Algorithm SHA256
     (Doi chieu voi file SHA256SUMS_CHROME_RUST.txt)

3. Yeu cau Microsoft Edge WebView2 Evergreen Runtime:
   - Windows 11 thuong da co san. Neu thieu, bo cai se thong bao va mo link chinh thuc:
     https://go.microsoft.com/fwlink/p/?LinkId=2124703

4. Chon thu muc luu video (tranh day o C: va loi OneDrive offline):
   - Khi tai file qua WebView2 se luon mo hop thoai chon noi luu (IFileSaveDialog).
   - Khi tai video/audio/thumbnail bang yt-dlp/ffmpeg se luon hoi thu muc luu va ghi nho
     trong SQLite; tranh dung OneDrive\Documents. Neu o dia dich con duoi 2 GB trong,
     ung dung se canh bao de ban chon o khac (vi du D:).

5. Cong cu yt-dlp & ffmpeg (tuy chon cho 480p-4K):
   - Bo cai ChromeRust_Setup.exe KHONG dong goi kem binary ben thu ba.
   - Thu tu do tu dong: <thu muc cai>\bin\ -> %LOCALAPPDATA%\chrome-rust\bin\ -> PATH.
   - Co the dat yt-dlp.exe va ffmpeg.exe vao %LOCALAPPDATA%\Programs\ChromeRust\bin\
     hoac bam nut "Cai cong cu tai 4K" trong giao dien tai xuong / Cai dat.

6. Xu ly loi mo video 0x80040900:
   - Neu Windows bao loi 0x80040900 / thieu ung dung mac dinh, Chrome Rust hien 3 lua chon:
     * Yes: Xem truc tiep trong tab <video> noi bo cua Chrome Rust.
     * No: Mo bang wmplayer / vlc / mpv / ffplay hoac hop thoai Open With.
     * Cancel: Dong thong bao.
   - Nut "Thu muc" dung Shell API (ILCreateFromPathW + SHOpenFolderAndSelectItems),
     tu bao loi neu file khong ton tai thay vi roi vao OneDrive\Documents.

7. Go cai dat an toan:
   - Start Menu -> Chrome Rust -> "Go cai dat Chrome Rust" (hoac Settings -> Apps).
   - Trinh go cai dat hoi ban muon giu hay xoa du lieu tai %LOCALAPPDATA%\chrome-rust\.
