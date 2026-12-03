@echo off
setlocal
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

echo === Sand3D: ejecutando RELEASE ===
cargo run --release -p sand3d-app --bin sand3d
if errorlevel 1 pause
