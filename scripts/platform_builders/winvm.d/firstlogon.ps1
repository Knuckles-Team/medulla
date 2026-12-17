# First-logon provisioning of the golden Windows image (run once by winvm create).
# Reads the payload drive it was started from, installs the SSH server, a Python and the
# C++ runtime, verifies every installer against the digests the host wrote, and powers off.
param([string]$Drive)
$ErrorActionPreference = 'Stop'
Start-Transcript -Path 'C:\winvm-firstlogon.log' -Force | Out-Null
try {
    $dir = Join-Path $Drive 'winvm'
    # 1. Verify the installers the host staged (names and sha256 in manifest.txt).
    foreach ($line in Get-Content (Join-Path $dir 'manifest.txt')) {
        $name, $want = $line -split '\s+', 2
        $got = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $dir $name)).Hash.ToLower()
        if ($got -ne $want.Trim().ToLower()) { throw "digest mismatch for $name" }
    }
    $sig = Get-AuthenticodeSignature (Join-Path $dir 'python-installer.exe')
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'Python Software Foundation') {
        throw "python installer signature: $($sig.Status) $($sig.SignerCertificate.Subject)"
    }

    # 2. SSH server from the staged archive; key login only, as the host's key.
    Expand-Archive -Path (Join-Path $dir 'OpenSSH-Win64.zip') -DestinationPath 'C:\Program Files' -Force
    Rename-Item 'C:\Program Files\OpenSSH-Win64' 'C:\Program Files\OpenSSH' -ErrorAction SilentlyContinue
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File 'C:\Program Files\OpenSSH\install-sshd.ps1'
    New-Item -ItemType Directory -Force -Path 'C:\ProgramData\ssh' | Out-Null
    $keys = 'C:\ProgramData\ssh\administrators_authorized_keys'
    Copy-Item (Join-Path $dir 'authorized_keys') $keys -Force
    & icacls.exe $keys /inheritance:r /grant 'Administrators:F' /grant 'SYSTEM:F' | Out-Null
    $conf = 'C:\ProgramData\ssh\sshd_config'
    if (-not (Test-Path $conf)) { Copy-Item 'C:\Program Files\OpenSSH\sshd_config_default' $conf }
    $text = Get-Content $conf -Raw
    $text = $text -replace '(?m)^#?PasswordAuthentication .*$', 'PasswordAuthentication no'
    $text = $text -replace '(?m)^#?PubkeyAuthentication .*$', 'PubkeyAuthentication yes'
    Set-Content -Path $conf -Value $text -Encoding ascii
    New-ItemProperty -Path 'HKLM:\SOFTWARE\OpenSSH' -Name DefaultShell -PropertyType String -Force `
        -Value 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' | Out-Null
    New-NetFirewallRule -Name winvm-sshd -DisplayName 'winvm sshd' -Enabled True -Direction Inbound `
        -Protocol TCP -Action Allow -LocalPort 22 | Out-Null
    Set-Service sshd -StartupType Automatic

    # 3. The C++ runtime and Python for all users.
    Start-Process (Join-Path $dir 'vc_redist.x64.exe') -ArgumentList '/install /quiet /norestart' -Wait
    Start-Process (Join-Path $dir 'python-installer.exe') -Wait `
        -ArgumentList '/quiet InstallAllUsers=1 PrependPath=1 Include_test=0 Include_launcher=0 Include_doc=0'

    # 4. Keep the throwaway machine quiet and fast: no updates, no real-time scanning.
    Set-MpPreference -DisableRealtimeMonitoring $true -ErrorAction SilentlyContinue
    Stop-Service wuauserv -ErrorAction SilentlyContinue
    Set-Service wuauserv -StartupType Disabled -ErrorAction SilentlyContinue
    & net.exe accounts /maxpwage:unlimited | Out-Null

    Set-Content 'C:\winvm-ready' (Get-Date -Format o)
} catch {
    Set-Content 'C:\winvm-failed' "$_"
}
Stop-Transcript | Out-Null
Stop-Computer -Force
