@echo off
rem Cargo runner for Windows targets (see core/.cargo/config.toml).
rem Binaries link libvlc.dll at load time, so the staged libvlc goes first on
rem PATH. libvlccore finds plugins\ next to itself.
if not exist "%~dp0dist\win64\bin\libvlc.dll" (
  echo libvlc is not staged: run "python engine\fetch.py win64" 1>&2
  exit /b 1
)
set "PATH=%~dp0dist\win64\bin;%PATH%"
%*
