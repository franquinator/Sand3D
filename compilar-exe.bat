@echo off
setlocal
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

echo === Sand3D: compilando EXE release ===
cargo build --release -p sand3d-app --bin sand3d
if errorlevel 1 goto :fail

echo.
echo === OK: EXE generado en target\release\sand3d.exe ===
start "" "%~dp0target\release\sand3d.exe"
pause
exit /b 0

:fail
echo.
echo === FALLÓ la compilación ===
pause
exit /b 1
