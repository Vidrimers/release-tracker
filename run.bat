@echo off
chcp 65001 >nul
cd /d "%~dp0"
if not exist tracker.exe call build.bat
if not exist tracker.exe exit /b 1
tracker.exe apply
start "" tracker.exe
