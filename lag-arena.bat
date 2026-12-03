@echo off
setlocal
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

REM === Configuracion fija para comparaciones reproducibles ===
REM Cambia la cantidad de intentos aca:
set A=5
REM Hilos del scheduler (vacio = default del sistema):
set THREADS=4
REM Prioridad: normal, high, realtime (cuidado con realtime)
set PRIORITY=high
REM Afinidad de CPU en hex (vacio = default). Ej: 1=1 core, F=4 cores, FF=8 cores
set AFFINITY=F

set /p N=Cuantos granos de arena queres probar? 
set /p NAME=Nombre opcional para el log (Enter = sin nombre): 

if "%N%"=="" set N=10000

echo.
echo === Sand3D: benchmark de lag (%N% granos, %A% intentos, 100 steps) ===
echo Compilando benchmark...
cargo build --release -p sand3d-runtime --example sand_lag
if errorlevel 1 goto :fail

set EXE=%~dp0target\release\examples\sand_lag.exe
set ARGS=%N% %A% "%NAME%" %THREADS%

if /I "%PRIORITY%"=="normal" (
  if "%AFFINITY%"=="" (
    "%EXE%" %ARGS%
  ) else (
    start /wait /affinity %AFFINITY% "" "%EXE%" %ARGS%
  )
) else (
  if "%AFFINITY%"=="" (
    start /wait /%PRIORITY% "" "%EXE%" %ARGS%
  ) else (
    start /wait /%PRIORITY% /affinity %AFFINITY% "" "%EXE%" %ARGS%
  )
)
if errorlevel 1 goto :fail

echo.
pause
exit /b 0

:fail
echo.
echo === FALLÓ el benchmark ===
pause
exit /b 1
