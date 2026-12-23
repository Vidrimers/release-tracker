@echo off
chcp 65001 >nul
cd /d "%~dp0"
set "PATH=%PATH%;%USERPROFILE%\.cargo\bin"
where cargo >nul 2>nul && goto build

echo Rust не установлен.
echo  1 - установить Rust и C++ Build Tools (несколько ГБ)
echo  2 - соберу на GitHub, ничего не устанавливать
echo  3 - выход
choice /c 123 /n /m "Выбор [1-3]: "
if errorlevel 3 exit /b 1
if errorlevel 2 goto github

where winget >nul 2>nul || goto manual
winget install -e --id Rustlang.Rustup
winget install -e --id Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
where cargo >nul 2>nul && goto build
echo Cargo пока не найден. Перезагрузите компьютер и запустите снова.
pause
exit /b 1

:manual
echo winget не найден. Открываю сайт установки Rust.
start https://rustup.rs
pause
exit /b 1

:github
echo.
echo 1. Залейте эту папку в репозиторий (вместе с папкой .github).
echo 2. На GitHub откройте Actions и скачайте артефакт tracker.
echo 3. Положите tracker.exe рядом с run.bat и запустите run.bat.
pause
exit /b 1

:build
copy /y VERSION VERSION.tmp >nul
powershell -NoProfile -ExecutionPolicy Bypass -File version.ps1
if errorlevel 1 goto fail
cargo build --release || goto fail
copy /y target\release\tracker.exe . >nul || goto locked
exit /b 0

:fail
copy /y VERSION.tmp VERSION >nul
echo Ошибка сборки, текст выше.
pause
exit /b 1

:locked
echo Не удалось заменить tracker.exe. Закройте трекер и повторите.
pause
exit /b 1
