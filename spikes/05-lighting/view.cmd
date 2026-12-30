@echo off
rem Fly around the night city from spike 5. Optional: view.cmd 2560 1440
set W=%LOCALAPPDATA%\valkyrie-spikes
"%W%\target\s5\lighting.exe" view "%W%\data\scene.bin" "%W%\target\s5" %*
