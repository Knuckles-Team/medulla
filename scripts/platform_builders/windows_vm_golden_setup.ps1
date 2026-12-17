# One-time setup INSIDE the golden Windows VM (MEDULLA-CONTRACT-R070.8). Run it as
# administrator after installing Windows and one supported Python, then shut the VM down
# and keep the disk image read-only: every test boots a fresh overlay of it.
#
# It registers a start-up task that runs the smoke script from the payload disc. It stores
# no credential, no network setting and no account password.
param([Parameter(Mandatory = $true)][string]$PythonExe)
$ErrorActionPreference = 'Stop'
& $PythonExe --version
if ($LASTEXITCODE -ne 0) { throw 'the named Python does not run' }
New-Item -ItemType Directory -Force -Path 'C:\smoke' | Out-Null
$launcher = @'
$disc = (Get-Volume | Where-Object { $_.FileSystemLabel -eq 'MEDULLA_SMOKE' } | Select-Object -First 1).DriveLetter
if ($disc) { & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "${disc}:\smoke.ps1" }
'@
Set-Content -Path 'C:\smoke\launch.ps1' -Value $launcher -Encoding UTF8
$action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument '-NoProfile -ExecutionPolicy Bypass -File C:\smoke\launch.ps1'
$trigger = New-ScheduledTaskTrigger -AtStartup
$principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -RunLevel Highest
Register-ScheduledTask -TaskName 'MedullaWheelSmoke' -Action $action -Trigger $trigger -Principal $principal -Force | Out-Null
Write-Output 'registered MedullaWheelSmoke'
