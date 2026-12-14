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
if not exist target\release\LlamaControl.exe goto :eof
rem eine laufende exe (Fenster oder --mcp) laesst sich nicht ueberschreiben, aber umbenennen
rem alte beiseitegelegte exes loeschen (in Benutzung: bleiben stehen)
for %%f in (LlamaControl*.alt) do del /q "%%f" 2>nul
if exist LlamaControl.exe ren LlamaControl.exe "LlamaControl.%RANDOM%%RANDOM%.alt"
copy /y target\release\LlamaControl.exe LlamaControl.exe >nul
