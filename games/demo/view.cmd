@echo off
rem A car on a block course by the sea, drawn by the engine. Double-click, or with options:
rem   view.cmd --full-screen
rem   view.cmd --size 2560x1440 --render-scale 0.75
rem Drive: W and S, A and D to steer, Space handbrake, R puts the car back. A controller works too.
rem Time of day: 1 midday, 2 sunset, 3 night. 4 starts and stops the rain's wet streets.
rem F1 leaves the car and flies: WASD, drag to look. F1 again returns. F11 full screen, Alt+F4 closes.
rem The first start builds the engine, which takes a few minutes.
pushd "%~dp0..\.."
echo Step 1 of 2: building the engine. After a change to its code this takes a few minutes.
cargo build --release -p valk
if errorlevel 1 goto failed
echo.
echo Step 2 of 2: building the game's code and opening the window.
target\release\valk.exe play --game games/demo %*
:failed
if errorlevel 1 pause
popd
