@echo off
chcp 65001 >nul
cd /d "%~dp0"
if not exist tracker.exe call build.bat
if not exist tracker.exe exit /b 1
set /p NAME=Имя: 
set /p URL=Ссылка: 
start "" /wait tracker.exe add "%NAME%" "%URL%"
if errorlevel 1 (echo Не добавлено: проверьте ссылку, дубликат и config.json) else (echo Добавлено)
pause
