@echo off
setlocal
cd /d "%~dp0"

if not exist "%~dp0target\release\sand3d.exe" (
  echo No se encontro target\release\sand3d.exe. Compila primero con compilar-exe.bat
  pause
  exit /b 1
)

start "" "%~dp0target\release\sand3d.exe"
