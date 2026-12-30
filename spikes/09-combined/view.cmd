@echo off
rem Fly around the whole scene from spike 9. Optional size: view.cmd 1920 1080
rem Upscaled: view.cmd 2560 1440 --output 3840 2160
rem 1 night, 2 sunset, 3 midday, V cycles viewpoints (beach, marina, sea, sky). WASD move, Q/E down/up, drag to look, Shift fast, T tour, P pause.
rem B looks at the building with rooms and people, C drives a truck into it, X puts it back.
set W=%LOCALAPPDATA%\valkyrie-spikes
rem Physics engine: PhysX unless you say otherwise. For Jolt: set VALK_PHYSICS=jolt before running.
if not defined VALK_PHYSICS set VALK_PHYSICS=physx
"%W%\target\s9\combined.exe" view "%W%\data\city.bin" "%W%\target\s9" %*
