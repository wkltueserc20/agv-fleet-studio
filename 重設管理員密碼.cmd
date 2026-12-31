@echo off
chcp 65001 >nul
setlocal
set "EXE=%~dp0rust-rcs-lab.exe"
if not exist "%EXE%" set "EXE=%~dp0target\debug\rust-rcs-lab.exe"
if not exist "%EXE%" set "EXE=%~dp0target\launcher\debug\rust-rcs-lab.exe"
if not exist "%EXE%" (
  echo 找不到執行檔，請先執行一次 啟動.cmd 或 build.ps1。
  pause
  exit /b 1
)
echo ================================================
echo   AGV Fleet Studio - 本機重設管理員 (admin) 密碼
echo   (不會刪除其他操作員／主管／工程師帳號，免重啟立即生效)
echo ================================================
set /p NEWPW=請輸入 admin 新密碼（至少 4 字元）: 
if "%NEWPW%"=="" (
  echo 已取消。
  pause
  exit /b 1
)
set "RCS_DATA_DIR=%~dp0data"
"%EXE%" --reset-admin "%NEWPW%"
pause
