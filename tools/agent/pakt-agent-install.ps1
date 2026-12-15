<#
.SYNOPSIS
    Installs the Pakt agent from the installation package (Administration → Connections).

.DESCRIPTION
    Checks the signatures of the package, creates the target folder with suitable rights, registers the agent
    with the one-time code and sets up a scheduled task. The one-time code is valid for 24 hours and only
    once; only this machine receives the actual key.

.PARAMETER Code
    One-time code from Administration → Connections, e.g. 7K4M-QX2P-9HTR-C3WD.

.PARAMETER Ziel
    Target folder, default C:\ProgramData\Pakt.

.PARAMETER Konto
    Service account for the scheduled task, preferably a gMSA (DOMAIN\gmsa-pakt$). Default: SYSTEM.

.PARAMETER Minuten
    Interval between runs in minutes, default 15.

.PARAMETER OhneAufgabe
    Do not set up a scheduled task (for trying out, needs no administrator rights).

.EXAMPLE
    Unblock-File .\*.ps1
    .\pakt-agent-install.ps1 -Code 7K4M-QX2P-9HTR-C3WD -Konto FIRMA\gmsa-pakt$
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Code,
    [string]$Ziel = (Join-Path $env:ProgramData 'Pakt'),
    [string]$Konto,
    [ValidateRange(5, 1440)][int]$Minuten = 15,
    [switch]$OhneAufgabe
)

$ErrorActionPreference = 'Stop'
$quelle = $PSScriptRoot

function Write-Step([string]$Text) { Write-Host "== $Text" }

# ---------------------------------------------------------------- Signatures

function ConvertFrom-DerSignature([byte[]]$Der) {
    if ($Der.Length -lt 8 -or $Der[0] -ne 0x30) { throw 'Die Signatur hat kein DER-Format.' }
    $pos = 2
    if ($Der[1] -band 0x80) { $pos = 2 + ($Der[1] -band 0x7f) }
    $out = New-Object byte[] 64
    foreach ($part in 0, 1) {
        if ($Der[$pos] -ne 0x02) { throw 'Die Signatur hat kein DER-Format.' }
        $len = [int]$Der[$pos + 1]
        $start = $pos + 2
        while ($len -gt 32 -and $Der[$start] -eq 0) { $start++; $len-- }
        if ($len -gt 32) { throw 'Die Signatur ist zu lang.' }
        [Array]::Copy($Der, $start, $out, $part * 32 + (32 - $len), $len)
        $pos = $start + $len
    }
    return $out
}

function Test-Signature([string]$File, [string]$KeyBase64) {
    $key = [Convert]::FromBase64String($KeyBase64.Trim())
    if ($key.Length -ne 64) { throw 'Der öffentliche Schlüssel muss 64 Byte (X||Y) haben.' }
    $point = New-Object System.Security.Cryptography.ECPoint
    $point.X = [byte[]]$key[0..31]
    $point.Y = [byte[]]$key[32..63]
    $parameters = New-Object System.Security.Cryptography.ECParameters
    $parameters.Curve = [System.Security.Cryptography.ECCurve+NamedCurves]::nistP256
    $parameters.Q = $point
    $ecdsa = [System.Security.Cryptography.ECDsa]::Create($parameters)
    $signature = ConvertFrom-DerSignature ([Convert]::FromBase64String((Get-Content -Raw "$File.sig").Trim()))
    return $ecdsa.VerifyData([IO.File]::ReadAllBytes($File), $signature, [System.Security.Cryptography.HashAlgorithmName]::SHA256)
}

Write-Step 'Signaturen prüfen'
$schluessel = (Get-Content -Raw (Join-Path $quelle 'update-key.txt')).Trim()
foreach ($name in 'pakt-agent.ps1', 'pakt-agent-install.ps1') {
    $file = Join-Path $quelle $name
    if (-not (Test-Path $file) -or -not (Test-Path "$file.sig")) { throw "$name oder seine Signatur fehlt im Paket." }
    if (-not (Test-Signature $file $schluessel)) { throw "Die Signatur von $name passt nicht. Paket neu herunterladen, nicht verwenden." }
    Write-Host "   $name in Ordnung"
}

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $OhneAufgabe -and -not $admin) { throw 'Bitte als Administrator ausführen (oder -OhneAufgabe zum Ausprobieren).' }

# ---------------------------------------------------------------- Folders and files

Write-Step "Ordner $Ziel"
New-Item -ItemType Directory -Force $Ziel | Out-Null
$rechte = @('/inheritance:r', '/grant:r', '*S-1-5-18:(OI)(CI)F', '*S-1-5-32-544:(OI)(CI)F')
# The service account needs write access because the agent updates itself.
if ($Konto) { $rechte += "${Konto}:(OI)(CI)M" }
if ($OhneAufgabe) { $rechte += "$([Security.Principal.WindowsIdentity]::GetCurrent().Name):(OI)(CI)F" }
& icacls.exe $Ziel @rechte | Out-Null
if ($LASTEXITCODE -ne 0) { throw "Rechte auf $Ziel konnten nicht gesetzt werden." }

Copy-Item (Join-Path $quelle 'pakt-agent.ps1'), (Join-Path $quelle 'update-key.txt') $Ziel -Force
$config = Join-Path $Ziel 'agent.json'
$vorlage = Get-Content -Raw -Encoding UTF8 (Join-Path $quelle 'agent.json') | ConvertFrom-Json
if (Test-Path $config) {
    # Keep the existing configuration, only update the address and the key for updates.
    $einstellungen = Get-Content -Raw -Encoding UTF8 $config | ConvertFrom-Json
    $einstellungen.url = $vorlage.url
} else {
    $einstellungen = $vorlage
}
$einstellungen | Add-Member -Force NoteProperty updateKey $schluessel
$einstellungen | Add-Member -Force NoteProperty tokenFile (Join-Path $Ziel 'agent-token.txt')
[IO.File]::WriteAllText($config, ($einstellungen | ConvertTo-Json -Depth 8), (New-Object Text.UTF8Encoding $false))

# ---------------------------------------------------------------- Registration

Write-Step 'Anmelden mit dem Einmal-Code'
$skript = Join-Path $Ziel 'pakt-agent.ps1'
& $skript -Config $config -Anmelden $Code

# ---------------------------------------------------------------- Scheduled task

if ($OhneAufgabe) {
    Write-Host "Fertig, ohne geplante Aufgabe. Ausführen: $skript -Config $config"
    return
}
Write-Step "Geplante Aufgabe alle $Minuten Minuten"
$aktion = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy RemoteSigned -File `"$skript`" -Config `"$config`""
$start = New-ScheduledTaskTrigger -Once -At (Get-Date).AddMinutes(2) -RepetitionInterval (New-TimeSpan -Minutes $Minuten)
if ($Konto) {
    $wer = New-ScheduledTaskPrincipal -UserId $Konto -LogonType Password -RunLevel Limited
} else {
    $wer = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
}
$optionen = New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew -StartWhenAvailable -ExecutionTimeLimit (New-TimeSpan -Hours 2)
Register-ScheduledTask -TaskName 'Pakt-Agent' -Description 'Meldet AD, Entra ID, Dateiserver und Exchange an Pakt' `
    -Action $aktion -Trigger $start -Principal $wer -Settings $optionen -Force | Out-Null
Write-Host 'Fertig. Der erste Lauf startet in zwei Minuten; Stand unter Verwaltung → Anbindungen.'
