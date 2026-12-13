@echo off
rem Baut LlamaControl.exe mit niedriger Prioritaet und 6 Jobs,
rem damit der Rechner beim Kompilieren bedienbar bleibt.
rem Aufruf: bauen.cmd [debug]   (ohne Argument: release)
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
set CARGO_BUILD_JOBS=6
set ART=--release
if /i "%~1"=="debug" set ART=
start "" /belownormal /b /wait cmd /c "cargo build %ART% > build.log 2>&1"
echo EXIT %ERRORLEVEL% >> build.log
if /i "%~1"=="debug" goto :eof
if exist target\release\LlamaControl.exe copy /y target\release\LlamaControl.exe LlamaControl.exe >nul
