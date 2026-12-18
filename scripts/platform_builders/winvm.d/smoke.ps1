# Wheel smoke inside the Windows VM, started over SSH by `winvm run`.
# One line per check on stdout: SMOKE:<check>:PASS|FAIL:<detail>. No network is used:
# the wheel and its dependency wheels were copied in beforehand.
param(
    [Parameter(Mandatory = $true)][string]$Dir,
    [string]$ExpectedVersion = '',
    [switch]$RequireDatabaseLibrary
)
$ErrorActionPreference = 'Continue'
function Report([string]$check, [bool]$ok, [string]$detail) {
    $state = if ($ok) { 'PASS' } else { 'FAIL' }
    Write-Output ("SMOKE:{0}:{1}:{2}" -f $check, $state, (($detail -replace '\x1b\[[0-9;]*m', '') -replace '[\r\n]+', ' '))
}
$python = 'C:\Program Files\Python313\python.exe'
$wheel = Get-ChildItem (Join-Path $Dir 'wheel') -Filter 'medulla-*.whl' | Select-Object -First 1
Report 'wheel-present' ($null -ne $wheel) "$($wheel.Name)"
if ($null -eq $wheel) { exit 1 }
$venv = Join-Path $Dir 'venv'
& $python -m venv $venv 2>&1 | Out-Null
$py = Join-Path $venv 'Scripts\python.exe'
$out = & $py -m pip install --no-index --find-links (Join-Path $Dir 'wheelhouse') --force-reinstall $wheel.FullName 2>&1 | Out-String
Report 'install' ($LASTEXITCODE -eq 0) ($out.Trim().Split("`n")[-1])
Report 'no-console-script' (-not (Test-Path (Join-Path $venv 'Scripts\medulla-server.exe'))) 'Scripts\medulla-server.exe'
Set-Location $Dir
$out = & $py -c "import medulla.numeric as n; v=[1.,2.,3.,4.]; assert n.sum(v)==10.0 and n.mean(v)==2.5" 2>&1 | Out-String
Report 'numeric-kernel' ($LASTEXITCODE -eq 0) $out
$out = & $py -c "import medulla.engine as e; print(e.__file__)" 2>&1 | Out-String
Report 'engine-kernel' ($LASTEXITCODE -eq 0) $out
$out = & $py (Join-Path $Dir 'probe_version.py') 2>&1 | Out-String
Report 'server-version' ($LASTEXITCODE -eq 0) $out
$out = & $py -c "import importlib.metadata as m, medulla; f=getattr(medulla,'medulla_version',None); v=m.version('medulla'); assert f is None or f()==v, (f(), v); print(v, 'exported' if f else 'not exported by this release')" 2>&1 | Out-String
$okVersion = ($LASTEXITCODE -eq 0) -and ((-not $ExpectedVersion) -or ($out.StartsWith($ExpectedVersion)))
Report 'medulla-version' $okVersion "$out expected=$ExpectedVersion"
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::OpenRead($wheel.FullName)
$names = $zip.Entries | ForEach-Object { $_.FullName }
$zip.Dispose()
Report 'wheel-has-server' ($names -contains 'medulla/_bin/medulla-server.exe') 'medulla/_bin/medulla-server.exe'
$hasDb = $names -contains 'medulla/_bin/duckdb.dll'
Report 'wheel-has-database-library' ($hasDb -or -not $RequireDatabaseLibrary) "medulla/_bin/duckdb.dll present=$hasDb required=$($RequireDatabaseLibrary.IsPresent)"
$out = & $py (Join-Path $Dir 'engine_roundtrip.py') 2>&1 | Out-String
Report 'engine-roundtrip' ($LASTEXITCODE -eq 0) $out
$env:NO_COLOR = '1'
$out = & $py (Join-Path $Dir 'roundtrip.py') 2>&1 | Out-String
Report 'server-roundtrip' ($LASTEXITCODE -eq 0) $out
$out = & $py (Join-Path $Dir 'roundtrip.py') --hard-kill 2>&1 | Out-String
Report 'server-hard-kill' ($LASTEXITCODE -eq 0) $out
