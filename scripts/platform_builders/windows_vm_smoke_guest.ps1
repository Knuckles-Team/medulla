# Guest side of the Windows wheel smoke test (MEDULLA-CONTRACT-R070.8).
#
# Runs inside the throwaway Windows VM from the payload disc labelled MEDULLA_SMOKE and
# mirrors scripts/release_wheel_smoke.sh. Every result is a line on the first serial port:
#   SMOKE:<check>:PASS|FAIL:<detail>      and finally      SMOKE_RESULT:PASS|FAIL
# The VM has no network and holds no credential. The script shuts the VM down at the end.
$ErrorActionPreference = 'Stop'
$port = New-Object System.IO.Ports.SerialPort 'COM1', 115200, 'None', 8, 'One'
$port.Open()
function Report([string]$check, [bool]$ok, [string]$detail) {
    $state = if ($ok) { 'PASS' } else { 'FAIL' }
    $script:failed = $script:failed -or (-not $ok)
    $port.WriteLine("SMOKE:${check}:${state}:$($detail -replace '[\r\n]+', ' ')")
}
$script:failed = $false
try {
    $disc = (Get-Volume | Where-Object { $_.FileSystemLabel -eq 'MEDULLA_SMOKE' } | Select-Object -First 1).DriveLetter
    if (-not $disc) { throw 'payload disc MEDULLA_SMOKE not found' }
    $root = "${disc}:\"
    $params = Get-Content (Join-Path $root 'params.json') -Raw | ConvertFrom-Json
    $python = if ($params.python) { $params.python } else { 'python' }
    $wheel = Get-ChildItem (Join-Path $root 'wheel') -Filter 'medulla-*.whl' | Select-Object -First 1
    Report 'wheel-present' ($null -ne $wheel) "$($wheel.Name)"
    $venv = 'C:\smoke\venv'
    if (Test-Path $venv) { Remove-Item -Recurse -Force $venv }
    & $python -m venv $venv
    $py = Join-Path $venv 'Scripts\python.exe'
    & $py -m pip install --no-index --find-links (Join-Path $root 'wheelhouse') --force-reinstall $wheel.FullName
    Report 'install' ($LASTEXITCODE -eq 0) "pip exit $LASTEXITCODE"

    # (1) The wheel installs no console script.
    $script = Join-Path $venv 'Scripts\medulla-server.exe'
    Report 'no-console-script' (-not (Test-Path $script)) $script

    # (2) Both extension modules import from the installed wheel, from a neutral directory.
    Set-Location 'C:\smoke'
    & $py -c "import medulla.numeric as n; v=[1.,2.,3.,4.]; assert n.sum(v)==10.0 and n.mean(v)==2.5"
    Report 'numeric-kernel' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE"
    & $py -c "import medulla.engine as e; print(e.__file__)"
    Report 'engine-kernel' ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE"

    # (3) The packaged server runs, so its database library resolved beside it, and it
    #     prints the wheel's own version (the Cargo spelling of a dev stamp differs).
    $probe = @'
import importlib.metadata as m, re, subprocess
from medulla.server_binary import resolve_server_binary
binary = resolve_server_binary()
version = m.version("medulla")
out = subprocess.run([binary, "--version"], capture_output=True, text=True, check=True).stdout.strip()
semver = re.sub(r"\.dev(\d+)$", r"-dev\1", version)
assert out in (f"medulla-server {version}", f"medulla-server {semver}"), (out, version)
print(out)
'@
    $probeOut = & $py -c $probe 2>&1
    Report 'server-version' ($LASTEXITCODE -eq 0) "$probeOut"

    # (4) The package reports the release version.
    $expected = if ($params.release_version) { $params.release_version } else { '' }
    $reported = & $py -c "import medulla; print(medulla.medulla_version())"
    $okVersion = ($LASTEXITCODE -eq 0) -and ((-not $expected) -or ($reported.Trim() -eq $expected))
    Report 'medulla-version' $okVersion "reported=$reported expected=$expected"

    # (5) The wheel carries the Windows server and its database library.
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($wheel.FullName)
    $names = $zip.Entries | ForEach-Object { $_.FullName }
    $zip.Dispose()
    Report 'wheel-has-server' ($names -contains 'medulla/_bin/medulla-server.exe') 'medulla/_bin/medulla-server.exe'
    Report 'wheel-has-database-library' ($names -contains 'medulla/_bin/duckdb.dll') 'medulla/_bin/duckdb.dll'
}
catch {
    Report 'harness' $false "$_"
}
$port.WriteLine("SMOKE_RESULT:$(if ($script:failed) { 'FAIL' } else { 'PASS' })")
$port.Close()
Stop-Computer -Force
