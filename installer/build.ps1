param([string]$Compiler)

$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    cargo build --locked --release
    if ($LASTEXITCODE -ne 0) { throw 'Taskbar Pulse release build failed.' }

    if (!$Compiler) {
        $onPath = Get-Command ISCC.exe -ErrorAction SilentlyContinue
        if ($onPath) { $Compiler = $onPath.Source }
        else {
            $Compiler = @(
                (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
                (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
            ) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
        }
    }
    if (!$Compiler) { throw 'Install Inno Setup 6 or use -Compiler to specify ISCC.exe.' }
    & $Compiler 'installer\TaskbarPulse.iss'
    if ($LASTEXITCODE -ne 0) { throw 'Installer compilation failed.' }

}
finally {
    Pop-Location
}
