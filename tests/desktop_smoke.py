"""Verify Taskbar Pulse on a Windows desktop using a silent media session."""

import ctypes
from ctypes import wintypes
import os
from pathlib import Path
import subprocess
import tempfile
import time
import wave


CLASS_PREFIX = "TaskbarMediaNetSpeed."
EXE = (
    Path(__file__).resolve().parents[1]
    / "target/x86_64-pc-windows-msvc/release/taskbar-pulse.exe"
)
POWERSHELL = (
    Path(os.environ["SystemRoot"])
    / "System32/WindowsPowerShell/v1.0/powershell.exe"
)
SILENT_PLAYER = r"""
$ErrorActionPreference = 'Stop'
$player = [Windows.Media.Playback.MediaPlayer, Windows.Media, ContentType=WindowsRuntime]::new()
$uri = [Uri]::new((Join-Path $PSScriptRoot 'silence.wav'))
$source = [Windows.Media.Core.MediaSource, Windows.Media, ContentType=WindowsRuntime]::CreateFromUri($uri)
try {
    $player.Volume = 0
    $player.Source = $source
    $player.Play()
    while (!(Test-Path -LiteralPath (Join-Path $PSScriptRoot 'pause'))) {
        Start-Sleep -Milliseconds 100
    }
    $player.Pause()
    while (!(Test-Path -LiteralPath (Join-Path $PSScriptRoot 'done'))) {
        Start-Sleep -Milliseconds 100
    }
}
finally {
    $player.Dispose()
    $source.Dispose()
}
"""

user32 = ctypes.WinDLL("user32", use_last_error=True)
enum_callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user32.EnumWindows.argtypes = [enum_callback, wintypes.LPARAM]
user32.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetWindowThreadProcessId.argtypes = [
    wintypes.HWND, ctypes.POINTER(wintypes.DWORD)
]
user32.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
user32.FindWindowW.restype = wintypes.HWND
user32.FindWindowExW.argtypes = [wintypes.HWND, wintypes.HWND, wintypes.LPCWSTR, wintypes.LPCWSTR]
user32.FindWindowExW.restype = wintypes.HWND
user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
user32.IsWindowVisible.argtypes = [wintypes.HWND]
user32.PostMessageW.argtypes = [
    wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM
]
WM_CLOSE = 0x0010
WM_COMMAND = 0x0111


def visible_windows(pid):
    found = {}

    @enum_callback
    def collect(hwnd, _):
        owner_pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner_pid))
        if owner_pid.value == pid and user32.IsWindowVisible(hwnd):
            name = ctypes.create_unicode_buffer(128)
            user32.GetClassNameW(hwnd, name, len(name))
            found[name.value] = hwnd
        return True

    user32.EnumWindows(collect, 0)
    return found


def bounds(pid, name):
    return window_bounds(visible_windows(pid).get(name))


def window_bounds(hwnd):
    rect = wintypes.RECT()
    if hwnd and user32.GetWindowRect(hwnd, ctypes.byref(rect)):
        return rect.left, rect.top, rect.right, rect.bottom
    return None


def wait_for(check, description, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.15)
    raise AssertionError(description)


def close_window(hwnd):
    user32.PostMessageW(hwnd, WM_CLOSE, 0, 0)


def exercise_settings(pid, command, bar):
    command("--settings")
    shared = wait_for(
        lambda: visible_windows(pid).get(CLASS_PREFIX + "Settings"),
        "Combined Settings did not open",
    )
    for button, window_class in (
        (100, "NetSpeed.Settings"),
        (101, "TaskbarMusic.Settings"),
    ):
        user32.PostMessageW(shared, WM_COMMAND, button, 0)
        window = wait_for(
            lambda: visible_windows(pid).get(window_class),
            f"Combined Settings did not open {window_class}",
        )
        close_window(window)
    close_window(shared)
    command("--stats")
    statistics = wait_for(
        lambda: visible_windows(pid).get("NetSpeed.Statistics"),
        "NetSpeed Statistics did not open",
    )
    if bar[3] - bar[1] > bar[2] - bar[0]:
        panel = window_bounds(statistics)
        assert panel[0] >= bar[2] or panel[2] <= bar[0], "Statistics overlaps the side taskbar"
    close_window(statistics)
    print("Combined Settings, both feature settings, and statistics opened.")


def exercise_playback(pid, temporary, bar, task_buttons):
    network = CLASS_PREFIX + "NetworkWidget"
    media = CLASS_PREFIX + "MediaWidget"
    idle = wait_for(lambda: bounds(pid, network), "The NetSpeed widget did not appear")
    assert not bounds(pid, media), "Pause other media before running this test"
    vertical = bar[3] - bar[1] > bar[2] - bar[0]
    if vertical:
        assert idle[2] - idle[0] == idle[3] - idle[1], "The side NetSpeed tile is not square"

    player_script = temporary / "play.ps1"
    player_script.write_text(SILENT_PLAYER, encoding="utf-8")
    with wave.open(str(temporary / "silence.wav"), "wb") as audio:
        audio.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
        audio.writeframes(bytes(2 * 8000 * 45))

    player = subprocess.Popen(
        [POWERSHELL, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", player_script],
        creationflags=subprocess.CREATE_NO_WINDOW,
    )
    try:
        playing = wait_for(
            lambda: bounds(pid, media),
            "Playing audio did not reveal the media widget",
            timeout=22,
        )
        compact = bounds(pid, network)
        assert compact is not None, "NetSpeed did not remain visible during playback"
        if vertical:
            assert compact[3] - compact[1] == idle[3] - idle[1], "The square tile changed size"
            assert 0 <= playing[1] - compact[3] <= 20, "The player is not below the tile"
            assert playing[3] - playing[1] > playing[2] - playing[0], "The player is not vertical"
            if task_buttons:
                assert playing[3] <= task_buttons[1] or compact[1] >= task_buttons[3], (
                    "The vertical widgets cover pinned or running app buttons"
                )
        else:
            assert compact[2] - compact[0] < idle[2] - idle[0], "NetSpeed did not shrink"
            assert 0 <= playing[0] - compact[2] <= 20, "Media controls are not beside NetSpeed"
        for widget in (compact, playing):
            assert bar[0] <= widget[0] < widget[2] <= bar[2], "Widget is outside the taskbar width"
            assert bar[1] <= widget[1] < widget[3] <= bar[3], "Widget is outside the taskbar height"
        (temporary / "pause").touch()
        wait_for(
            lambda: not bounds(pid, media) and bounds(pid, network) == idle,
            "Pausing did not hide the media controls and restore the original NetSpeed width",
        )
        (temporary / "done").touch()
        assert player.wait(timeout=8) == 0, "The silent test player did not exit cleanly"
        if vertical:
            print("Playback showed the stacked player and pausing restored the standalone tile.")
        else:
            print("Playback compacted NetSpeed and pausing restored its full width.")
    finally:
        if player.poll() is None:
            player.terminate()
            player.wait(timeout=8)


def main():
    assert EXE.is_file(), "Build the release executable before running this test"
    taskbar = user32.FindWindowW("Shell_TrayWnd", None)
    bar = window_bounds(taskbar)
    assert bar, "The Explorer taskbar is unavailable"
    tasks = user32.FindWindowExW(taskbar, None, "ReBarWindow32", None)
    task_buttons = window_bounds(tasks) if tasks and user32.IsWindowVisible(tasks) else None
    assert not user32.FindWindowW(CLASS_PREFIX + "Controller", None), (
        "Exit Taskbar Pulse before running this test"
    )
    with tempfile.TemporaryDirectory(prefix="taskbar-pulse-smoke-") as temporary:
        temporary = Path(temporary)
        environment = dict(os.environ, LOCALAPPDATA=str(temporary))
        configuration = temporary / "TaskbarMediaNetSpeed/NetSpeed/settings.json"
        configuration.parent.mkdir(parents=True)
        configuration.write_text('{"ping": false}', encoding="utf-8")

        def command(flag):
            subprocess.run(
                [EXE, flag], env=environment, check=True, timeout=10,
                creationflags=subprocess.CREATE_NO_WINDOW,
            )

        app = subprocess.Popen(
            [EXE, "--startup"], env=environment, creationflags=subprocess.CREATE_NO_WINDOW
        )
        try:
            wait_for(
                lambda: user32.FindWindowW(CLASS_PREFIX + "Controller", None),
                "Taskbar Pulse did not start",
            )
            exercise_settings(app.pid, command, bar)
            exercise_playback(app.pid, temporary, bar, task_buttons)
            command("--exit")
            assert app.wait(timeout=10) == 0, "Taskbar Pulse did not exit cleanly"
            print("Taskbar Pulse shut down cleanly.")
        finally:
            if app.poll() is None:
                try:
                    command("--exit")
                    app.wait(timeout=10)
                finally:
                    if app.poll() is None:
                        app.terminate()
                        app.wait(timeout=10)


if __name__ == "__main__":
    main()
