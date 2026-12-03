@echo off
setlocal
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

echo === Sand3D: fmt ===
cargo fmt --all -- --check
if errorlevel 1 goto :fail

echo.
echo === Sand3D: check workspace ===
cargo check --workspace --all-targets
if errorlevel 1 goto :fail

echo.
echo === Sand3D: tests ===
cargo test --workspace
if errorlevel 1 goto :fail

echo.
echo === Sand3D: clippy ===
cargo clippy --workspace --all-targets -- -D warnings
if errorlevel 1 goto :fail

echo.
echo === Sand3D: check wasm32 ===
cargo check -p sand3d-web --target wasm32-unknown-unknown
if errorlevel 1 goto :fail

echo.
echo === OK: todas las verificaciones pasaron ===
pause
exit /b 0

:fail
echo.
echo === FALLÓ: revisá el error de arriba ===
pause
exit /b 1
