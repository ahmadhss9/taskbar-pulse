# Taskbar Pulse

Taskbar Pulse shows live network speed and media controls on the Windows taskbar. It runs as one app without a notification-area icon.

## Install

Download the [latest release](https://github.com/ahmadhss9/taskbar-pulse/releases/latest). Choose the x64 installer for Start menu shortcuts and optional sign-in startup, or run the standalone executable. Taskbar Pulse supports 64-bit Windows 10 version 1809 or later and Windows 11.

Close any running standalone NetSpeed and Taskbar Music widgets before launching Taskbar Pulse so they do not overlap.

## Use the widget

- **Top or bottom taskbar** — Pulse uses the horizontal layout.
- **Left or right taskbar** — Pulse shows an icon-sized NetSpeed tile and places the player below it during playback. Drag down the vertical timeline to seek forward. Click NetSpeed for the full statistics and graph. Use Windows taskbar settings to change edges when your Windows build offers that option.

- **Nothing playing** — NetSpeed displays download and upload rates, latency, and the traffic graph at its configured width.
- **Playing** — On a horizontal taskbar, NetSpeed uses 80% of its configured width and media controls appear beside it. Media controls work with players that expose a Windows media session. If the taskbar does not have room for both sections, NetSpeed can stay visible on its own.
- Click NetSpeed for session statistics. Use the media controls to switch tracks, pause, seek, or choose a source. Scroll over the speaker to change system output volume. Resume from the player or keyboard media keys after the controls hide.
- Drag either section to reposition the group. Right-click either section for **Combined Settings**, individual **NetSpeed Settings** and **Media Settings**, or **Exit**.
- In **Combined Settings**, open either feature's settings, toggle sign-in startup, or reset the group position.

The installer adds Settings and Statistics shortcuts to Start. From a terminal, use any of the following arguments with `taskbar-pulse.exe`.

| Argument | Action |
| --- | --- |
| `--settings` | Open Combined Settings |
| `--netspeed-settings` | Open NetSpeed Settings |
| `--media-settings` | Open Media Settings |
| `--stats` | Open NetSpeed statistics |
| `--exit` | Close Taskbar Pulse |

Launching the executable again while Pulse is running opens Combined Settings. Pulse stores its settings and session history under `%LOCALAPPDATA%\TaskbarMediaNetSpeed` and uses separate data from the original apps.

## Build and test

Install Rust with the `x86_64-pc-windows-msvc` target, Visual Studio Build Tools with a Windows SDK, and Inno Setup 6 for installer builds.

~~~powershell
cargo test --locked
cargo build --locked --release
.\installer\build.ps1
~~~

The standalone executable is `target\x86_64-pc-windows-msvc\release\taskbar-pulse.exe`. The installer is written to `dist`. Pass `-Compiler` to the installer script if Inno Setup is installed in a custom location.

Run the desktop smoke test from the repository root with Python 3 and Windows PowerShell 5 on a desktop with a visible Explorer taskbar. Exit Taskbar Pulse and pause other media first. The test uses isolated settings and silent local audio.

~~~powershell
python .\tests\desktop_smoke.py
~~~

The release includes the [NetSpeed notices](NETSPEED-NOTICES.txt) and [Taskbar Music notices](TASKBAR-MUSIC-NOTICES.txt).
