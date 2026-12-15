<#
.SYNOPSIS
    Agent for Pakt: reads Active Directory, Entra ID, file servers and Exchange Online and reports
    a snapshot. If it may write, it fetches approved changes and carries them out.

.DESCRIPTION
    Runs in the company network on a Windows server (e.g. as a scheduled task every 15 minutes under
    a gMSA). Pakt itself never connects into the company network: the agent opens the connection
    and identifies itself with its own key (Administration → Connections → Create agent).

    Required, depending on the configuration:
      - Active Directory: RSAT module ActiveDirectory, read access; to fulfil changes, rights on the groups
      - Entra ID:         module Microsoft.Graph (app with certificate: User.Read.All, GroupMember.ReadWrite.All,
                          AuditLog.Read.All for the last sign-in)
      - File servers:      read access to the shares (read only, the agent never changes ACLs)
      - Exchange Online:  module ExchangeOnlineManagement (app with certificate, role Exchange Recipient Administrator)

.PARAMETER Config
    Path to the configuration (JSON), template: pakt-agent.example.json.

.PARAMETER Simulation
    Use a JSON file instead of the real systems (for trying out and for tests). Fulfilled
    tasks then change this file.

.PARAMETER NurLesen
    Only report the snapshot, do not fetch tasks.

.PARAMETER KeinUpdate
    Do not ask for a new version of the agent. Otherwise the agent takes a new version from
    Pakt if its signature matches the public key "updateKey" in the configuration (ECDSA
    P-256, signed with tools/agent-sign.sh), backs itself up as .bak and runs the new version next time.

.PARAMETER Anmelden
    Exchange the one-time code from Administration → Connections for a key of its own and store it in "tokenFile"
    (readable only by SYSTEM, administrators and the running account). The script then ends.

.EXAMPLE
    .\pakt-agent.ps1 -Config C:\ProgramData\Pakt\agent.json -Anmelden 7K4M-QX2P-9HTR-C3WD
.EXAMPLE
    .\pakt-agent.ps1 -Config C:\ProgramData\Pakt\agent.json
.EXAMPLE
    .\pakt-agent.ps1 -Config .\agent.json -Simulation .\simulation.json
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Config,
    [string]$Simulation,
    [switch]$NurLesen,
    [switch]$KeinUpdate,
    [string]$Anmelden
)

$ErrorActionPreference = 'Stop'
$Version = '1.3'
# PowerShell 5.1 may otherwise not speak TLS 1.2.
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

function Write-Log([string]$Text) {
    Write-Host ("{0:yyyy-MM-dd HH:mm:ss}  {1}" -f (Get-Date), $Text)
}

$settings = Get-Content -Raw -Encoding UTF8 -Path $Config | ConvertFrom-Json
$base = ([string]$settings.url).TrimEnd('/')
if (-not $base.StartsWith('https://') -and -not $base.StartsWith('http://127.0.0.1') -and -not $base.StartsWith('http://localhost')) {
    throw "Die Adresse von Pakt muss mit https:// beginnen (nur für Tests auch http://127.0.0.1)."
}
if ($Anmelden) {
    $body = @{ code = $Anmelden; host = $env:COMPUTERNAME } | ConvertTo-Json -Compress
    try {
        $reply = Invoke-RestMethod -Method POST -Uri "$base/api/agent/enroll" -UserAgent "pakt-agent/$Version" -UseBasicParsing `
            -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($body))
    } catch {
        throw "Anmeldung abgelehnt: Der Einmal-Code ist ungültig, verbraucht oder abgelaufen, oder Pakt ist nicht erreichbar ($($_.Exception.Message))."
    }
    $file = [string]$settings.tokenFile
    if (-not $file) { throw 'Bitte "tokenFile" in der Konfiguration eintragen; dort liegt danach der Schlüssel.' }
    # First the empty file with tight permissions, then the key goes in.
    [IO.File]::WriteAllText($file, '')
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    & icacls.exe $file /inheritance:r /grant:r '*S-1-5-18:F' '*S-1-5-32-544:F' "*${me}:F" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Rechte auf $file konnten nicht gesetzt werden." }
    [IO.File]::WriteAllText($file, $reply.token)
    # A service account (gMSA) with rights on the folder must be able to read the key.
    $folder = Split-Path -Parent $file
    foreach ($rule in (Get-Acl $folder).Access) {
        $name = [string]$rule.IdentityReference
        if ($name -match '\$$') { & icacls.exe $file /grant "${name}:R" | Out-Null }
    }
    Write-Log "Angemeldet als „$($reply.name)“. Schlüssel liegt in $file."
    return
}

# Key: environment variable, file (with NTFS rights only for the service account) or configuration.
$token = $env:PAKT_AGENT_TOKEN
if (-not $token -and $settings.tokenFile -and (Test-Path -LiteralPath $settings.tokenFile)) { $token = (Get-Content -Raw -Path $settings.tokenFile).Trim() }
if (-not $token) { $token = [string]$settings.token }
if (-not $token -or -not $token.StartsWith('rga_')) { throw 'Kein gültiger Schlüssel (rga_…) gefunden.' }

$headers = @{ Authorization = "Bearer $token" }
$agent = "pakt-agent/$Version"

function Invoke-Pakt([string]$Method, [string]$Path, $Body) {
    $params = @{ Method = $Method; Uri = "$base$Path"; Headers = $headers; UserAgent = $agent; UseBasicParsing = $true }
    if ($null -ne $Body) {
        $json = $Body | ConvertTo-Json -Depth 12 -Compress
        $params.Body = [Text.Encoding]::UTF8.GetBytes($json)
        $params.ContentType = 'application/json; charset=utf-8'
    }
    Invoke-RestMethod @params
}

function ConvertTo-Iso($Value) {
    if ($null -eq $Value -or $Value -eq 0) { return '' }
    if ($Value -is [long] -or $Value -is [int64]) { $Value = [DateTime]::FromFileTimeUtc($Value) }
    if ($Value -is [DateTime]) { return $Value.ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ') }
    return [string]$Value
}

$errors = New-Object System.Collections.Generic.List[string]

# ---------------------------------------------------------------- Self-update

# DER signature (SEQUENCE of r and s) into r||s with 32 bytes each, as .NET expects it.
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

# Checks the signature of the file against the public key (Base64 of X||Y, 32 bytes each).
function Test-AgentSignature([byte[]]$Data, [string]$SignatureBase64, [string]$KeyBase64) {
    $key = [Convert]::FromBase64String($KeyBase64.Trim())
    if ($key.Length -ne 64) { throw 'updateKey muss 64 Byte (X||Y) haben.' }
    $point = New-Object System.Security.Cryptography.ECPoint
    $point.X = [byte[]]$key[0..31]
    $point.Y = [byte[]]$key[32..63]
    $parameters = New-Object System.Security.Cryptography.ECParameters
    $parameters.Curve = [System.Security.Cryptography.ECCurve+NamedCurves]::nistP256
    $parameters.Q = $point
    $ecdsa = [System.Security.Cryptography.ECDsa]::Create($parameters)
    $signature = ConvertFrom-DerSignature ([Convert]::FromBase64String($SignatureBase64.Trim()))
    return $ecdsa.VerifyData($Data, $signature, [System.Security.Cryptography.HashAlgorithmName]::SHA256)
}

function Update-Agent {
    $info = Invoke-Pakt 'GET' '/api/agent/update' $null
    if (-not $info.available -or [version]$info.version -le [version]$Version) { return }
    if (-not $settings.updateKey) {
        $errors.Add("Neue Version $($info.version) verfügbar, aber ohne updateKey in der Konfiguration keine Selbstaktualisierung.")
        return
    }
    $file = $PSCommandPath
    $download = "$file.new"
    Invoke-WebRequest -Uri "$base/api/agent/update/script" -Headers $headers -UserAgent $agent -UseBasicParsing -OutFile $download
    $bytes = [IO.File]::ReadAllBytes($download)
    $sha = New-Object System.Security.Cryptography.SHA256Managed
    $hash = ([BitConverter]::ToString($sha.ComputeHash($bytes)) -replace '-', '').ToLower()
    $valid = $false
    if ($hash -eq $info.sha256) { $valid = Test-AgentSignature $bytes ([string]$info.signature) ([string]$settings.updateKey) }
    if (-not $valid) {
        Remove-Item $download -Force
        $errors.Add("Update auf $($info.version) abgelehnt: Signatur oder Prüfsumme passt nicht.")
        Write-Log "Update auf $($info.version) abgelehnt: Signatur oder Prüfsumme passt nicht."
        return
    }
    Copy-Item $file "$file.bak" -Force
    Move-Item $download $file -Force
    Write-Log "Agent auf $($info.version) aktualisiert (vorher $Version), gilt ab dem nächsten Lauf. Sicherung: $file.bak"
}

if (-not $KeinUpdate) {
    try { Update-Agent } catch { $errors.Add("Selbstaktualisierung: $($_.Exception.Message)") }
}

# ---------------------------------------------------------------- Read source data

# Convert a distinguished name to a path such as Company/Sales/Inside Sales.
function Get-OuPath([string]$DistinguishedName) {
    $parts = @([regex]::Split($DistinguishedName, '(?<!\\),') | Where-Object { $_ -like 'OU=*' } |
        ForEach-Object { ($_.Substring(3) -replace '\\,', ',') -replace '/', '-' })
    [Array]::Reverse($parts)
    return ($parts -join '/')
}

function Get-AdSnapshot {
    Import-Module ActiveDirectory
    $ad = $settings.ad
    $search = @{ Filter = '*'; Properties = @('mail', 'employeeID', 'lastLogonTimestamp', 'whenCreated', 'displayName', 'department', 'title', 'manager') }
    if ($ad.searchBase) { $search.SearchBase = $ad.searchBase }
    if ($ad.server) { $search.Server = $ad.server }
    $users = @(Get-ADUser @search)
    $loginOf = @{}
    foreach ($u in $users) { $loginOf[[string]$u.DistinguishedName] = [string]$u.SamAccountName }
    $accounts = foreach ($u in $users) {
        $manager = ''
        if ($u.manager -and $loginOf.ContainsKey([string]$u.manager)) { $manager = $loginOf[[string]$u.manager] }
        [ordered]@{
            id = [string]$u.ObjectGUID; login = $u.SamAccountName; name = [string]$u.displayName; mail = [string]$u.mail
            employee_id = [string]$u.employeeID; enabled = [bool]$u.Enabled
            last_logon = ConvertTo-Iso $u.lastLogonTimestamp; created = ConvertTo-Iso $u.whenCreated
            ou = Get-OuPath $u.DistinguishedName; department = [string]$u.department; title = [string]$u.title; manager = $manager
        }
    }
    $groups = foreach ($pattern in @($ad.groups)) {
        $groupSearch = @{ Filter = "Name -like '$pattern'"; Properties = @('description') }
        if ($ad.server) { $groupSearch.Server = $ad.server }
        foreach ($g in Get-ADGroup @groupSearch) {
            $members = @(Get-ADGroupMember -Identity $g -Recursive | Where-Object { $_.objectClass -eq 'user' } | ForEach-Object { $_.SamAccountName })
            # Groups the account is a direct member of (AGDLP): the access paths on folders derive from them.
            $nested = @(Get-ADGroupMember -Identity $g | Where-Object { $_.objectClass -eq 'group' } | ForEach-Object { $_.SamAccountName })
            [ordered]@{ name = $g.SamAccountName; description = [string]$g.description; members = $members; groups = $nested }
        }
    }
    @{ accounts = @($accounts); groups = @($groups) }
}

function Get-EntraSnapshot {
    Import-Module Microsoft.Graph.Users, Microsoft.Graph.Groups
    $e = $settings.entra
    Connect-MgGraph -TenantId $e.tenantId -ClientId $e.clientId -CertificateThumbprint $e.certificateThumbprint -NoWelcome | Out-Null
    $properties = 'id,userPrincipalName,displayName,mail,employeeId,accountEnabled,createdDateTime'
    if ($e.signInActivity) { $properties += ',signInActivity' }
    $accounts = foreach ($u in Get-MgUser -All -Property $properties) {
        $last = ''
        if ($u.SignInActivity) { $last = ConvertTo-Iso $u.SignInActivity.LastSignInDateTime }
        [ordered]@{
            id = $u.Id; login = $u.UserPrincipalName; name = [string]$u.DisplayName; mail = [string]$u.Mail
            employee_id = [string]$u.EmployeeId; enabled = [bool]$u.AccountEnabled; last_logon = $last; created = ConvertTo-Iso $u.CreatedDateTime
        }
    }
    $groups = foreach ($prefix in @($e.groupPrefixes)) {
        foreach ($g in Get-MgGroup -All -Filter "startswith(displayName,'$prefix')") {
            $members = @(Get-MgGroupMember -GroupId $g.Id -All | ForEach-Object { $_.AdditionalProperties['userPrincipalName'] } | Where-Object { $_ })
            [ordered]@{ name = $g.DisplayName; description = [string]$g.Description; members = $members }
        }
    }
    @{ accounts = @($accounts); groups = @($groups) }
}

$builtin = '^(BUILTIN|VORDEFINIERT|NT AUTHORITY|NT-AUTORIT.T|CREATOR OWNER|ERSTELLER-BESITZER|SYSTEM)'
$broad = '(\\|^)(Jeder|Everyone|Authenticated Users|Authentifizierte Benutzer|Dom.nen-Benutzer|Domain Users|Benutzer|Users)$'

function Get-FilesSnapshot($UserLogins) {
    $f = $settings.files
    $depth = 1
    if ($f.depth) { $depth = [int]$f.depth }
    $acls = foreach ($root in @($f.paths)) {
        try {
            $folders = @(Get-Item -LiteralPath $root) + @(Get-ChildItem -LiteralPath $root -Directory -Depth ($depth - 1) -ErrorAction SilentlyContinue)
        } catch {
            $errors.Add("Dateiserver $root nicht lesbar: $($_.Exception.Message)")
            continue
        }
        foreach ($folder in $folders) {
            try { $acl = Get-Acl -LiteralPath $folder.FullName } catch { $errors.Add("ACL von $($folder.FullName): $($_.Exception.Message)"); continue }
            foreach ($ace in $acl.Access) {
                $identity = [string]$ace.IdentityReference
                $short = ($identity -split '\\')[-1]
                $kind = 'group'
                if ($identity -match '^S-1-5-21-') { $kind = 'orphan' }
                elseif ($identity -match $broad) { $kind = 'everyone' }
                elseif ($identity -match $builtin) { $kind = 'builtin' }
                elseif ($UserLogins.Contains($short.ToLower())) { $kind = 'user' }
                [ordered]@{
                    path = $folder.FullName; identity = $identity; sid = $(if ($kind -eq 'orphan') { $identity } else { '' })
                    kind = $kind; rights = [string]$ace.FileSystemRights; inherited = [bool]$ace.IsInherited
                    deny = ($ace.AccessControlType -eq 'Deny')
                }
            }
        }
    }
    @{ acls = @($acls) }
}

function Connect-Exchange {
    Import-Module ExchangeOnlineManagement
    $x = $settings.exchange
    Connect-ExchangeOnline -AppId $x.appId -CertificateThumbprint $x.certificateThumbprint -Organization $x.organization -ShowBanner:$false | Out-Null
}

function Get-ExchangeSnapshot {
    Connect-Exchange
    $x = $settings.exchange
    $mailboxes = @($x.mailboxes)
    if ($mailboxes.Count -eq 0) { $mailboxes = @(Get-EXOMailbox -RecipientTypeDetails SharedMailbox -ResultSize Unlimited | ForEach-Object { $_.PrimarySmtpAddress }) }
    $permissions = foreach ($mbx in $mailboxes) {
        foreach ($p in Get-EXOMailboxPermission -Identity $mbx | Where-Object { -not $_.IsInherited -and $_.User -notlike 'NT AUTHORITY*' -and $_.AccessRights -contains 'FullAccess' }) {
            [ordered]@{ mailbox = [string]$mbx; login = [string]$p.User; right = 'FullAccess' }
        }
        foreach ($p in Get-EXORecipientPermission -Identity $mbx | Where-Object { $_.Trustee -notlike 'NT AUTHORITY*' -and $_.AccessRights -contains 'SendAs' }) {
            [ordered]@{ mailbox = [string]$mbx; login = [string]$p.Trustee; right = 'SendAs' }
        }
        foreach ($delegate in @((Get-EXOMailbox -Identity $mbx -Properties GrantSendOnBehalfTo).GrantSendOnBehalfTo)) {
            $recipient = Get-EXORecipient -Identity $delegate -ErrorAction SilentlyContinue
            if ($recipient) { [ordered]@{ mailbox = [string]$mbx; login = [string]$recipient.PrimarySmtpAddress; right = 'SendOnBehalf' } }
        }
    }
    @{ permissions = @($permissions) }
}

# ---------------------------------------------------------------- Apply changes

function Set-Membership([string]$System, [string]$Change, [string]$Group, [string[]]$Logins) {
    foreach ($login in $Logins) {
        if ($System -eq 'entra') {
            $user = Get-MgUser -UserId $login
            $group = Get-MgGroup -Filter "displayName eq '$($Group.Replace("'", "''"))'" | Select-Object -First 1
            if (-not $group) { throw "Gruppe $Group nicht gefunden" }
            if ($Change -eq 'add') { New-MgGroupMember -GroupId $group.Id -DirectoryObjectId $user.Id }
            else { Remove-MgGroupMemberByRef -GroupId $group.Id -DirectoryObjectId $user.Id }
        } else {
            $server = @{}
            if ($settings.ad.server) { $server.Server = $settings.ad.server }
            if ($Change -eq 'add') { Add-ADGroupMember -Identity $Group -Members $login @server }
            else { Remove-ADGroupMember -Identity $Group -Members $login -Confirm:$false @server }
        }
    }
}

function Set-MailboxRight([string]$Change, [string]$Target, [string[]]$Logins) {
    $mailbox, $right = $Target -split ':', 2
    foreach ($login in $Logins) {
        switch ($right) {
            'FullAccess' {
                if ($Change -eq 'add') { Add-MailboxPermission -Identity $mailbox -User $login -AccessRights FullAccess -AutoMapping $false | Out-Null }
                else { Remove-MailboxPermission -Identity $mailbox -User $login -AccessRights FullAccess -Confirm:$false }
            }
            'SendAs' {
                if ($Change -eq 'add') { Add-RecipientPermission -Identity $mailbox -Trustee $login -AccessRights SendAs -Confirm:$false | Out-Null }
                else { Remove-RecipientPermission -Identity $mailbox -Trustee $login -AccessRights SendAs -Confirm:$false }
            }
            'SendOnBehalf' {
                if ($Change -eq 'add') { Set-Mailbox -Identity $mailbox -GrantSendOnBehalfTo @{ Add = $login } }
                else { Set-Mailbox -Identity $mailbox -GrantSendOnBehalfTo @{ Remove = $login } }
            }
            default { throw "Unbekanntes Postfachrecht: $right" }
        }
    }
}

# ---------------------------------------------------------------- Limits of the agent
# The agent checks every task itself against its configuration before changing anything. So even a
# taken-over Pakt server (or a wrongly maintained target in the rights catalogue) can only change what is
# allowed here: no groups outside the patterns, no protected groups or accounts (domain admins,
# adminCount=1, built-in accounts), no groups with Entra roles, no foreign mailboxes and not
# more disables per run than configured.

# Built-in and privileged groups (RID at the end of the SID): domain admins, domain controllers, schema,
# enterprise admins, policy creators, read-only DCs, key admins, RAS/IAS and others.
$script:ProtectedRids = @(498, 512, 516, 517, 518, 519, 520, 521, 526, 527, 553)
$script:Disabled = 0

function Get-WritePatterns([string]$System) {
    switch ($System) {
        'entra' { if ($settings.entra.writeGroupPrefixes) { return @($settings.entra.writeGroupPrefixes | ForEach-Object { "$_*" }) }
                  return @($settings.entra.groupPrefixes | Where-Object { $_ } | ForEach-Object { "$_*" }) }
        default { if ($settings.ad.writeGroups) { return @($settings.ad.writeGroups) }
                  return @($settings.ad.groups | Where-Object { $_ }) }
    }
}

function Test-Pattern([string]$Name, [string[]]$Patterns) {
    foreach ($pattern in $Patterns) { if ($Name -like $pattern) { return $true } }
    return $false
}

# Check without access to the systems (also applies in the simulation).
function Assert-TaskShape($Task) {
    $logins = @($Task.logins)
    if ($logins.Count -eq 0 -or -not $logins[0]) { throw 'Kein Konto der Person im Zielsystem bekannt.' }
    foreach ($login in $logins) {
        if ([string]$login -notmatch "^[\w.@+\-' ]{1,256}$") { throw "Abgelehnt: ungewöhnlicher Kontoname $login." }
    }
    switch ($Task.change) {
        'disable' {
            $max = 10
            if ($null -ne $settings.maxDisablePerRun) { $max = [int]$settings.maxDisablePerRun }
            if ($script:Disabled + $logins.Count -gt $max) {
                # Postponed without a result: Pakt offers the task again after 30 minutes.
                throw "ZURUECKGESTELLT: mehr als $max Sperren in einem Lauf (maxDisablePerRun). Bitte prüfen, ob die Austritte stimmen."
            }
        }
        { $_ -in 'add', 'remove' } {
            if ($Task.system -eq 'exchange') {
                $mailbox, $right = ([string]$Task.target) -split ':', 2
                if ($right -notin 'FullAccess', 'SendAs', 'SendOnBehalf') { throw "Unbekanntes Postfachrecht: $right" }
                $allowed = @($settings.exchange.mailboxes | Where-Object { $_ })
                if ($allowed.Count -gt 0 -and -not ($allowed | Where-Object { $_ -eq $mailbox })) {
                    throw "Abgelehnt: Postfach $mailbox steht nicht unter exchange.mailboxes in der Konfiguration des Agenten."
                }
            } else {
                $patterns = Get-WritePatterns $Task.system
                if ($patterns.Count -eq 0) { throw "Abgelehnt: Für $($Task.system) sind in der Konfiguration keine Gruppen zum Schreiben freigegeben." }
                if (-not (Test-Pattern ([string]$Task.target) $patterns)) {
                    throw "Abgelehnt: Gruppe $($Task.target) passt zu keinem Muster in der Konfiguration des Agenten ($($patterns -join ', '))."
                }
            }
        }
        default { throw "Unbekannte Änderung: $($Task.change)" }
    }
}

function Test-ProtectedSid([string]$Sid) {
    if ($Sid -like 'S-1-5-32-*') { return $true }
    $rid = [int]($Sid -split '-')[-1]
    return $script:ProtectedRids -contains $rid
}

# Check against the real systems, right before the change.
function Assert-TaskTarget($Task) {
    $server = @{}
    if ($settings.ad.server) { $server.Server = $settings.ad.server }
    $needsAdUser = $Task.change -eq 'disable' -or $Task.system -in 'ad', 'files'
    if ($needsAdUser) {
        foreach ($login in @($Task.logins)) {
            $user = Get-ADUser -Identity $login -Properties adminCount, objectSid @server
            $rid = [int]([string]$user.SID -split '-')[-1]
            if ($user.adminCount -eq 1 -or $rid -in 500, 502) { throw "Abgelehnt: $login ist ein geschütztes Konto (adminCount oder eingebautes Konto)." }
            if ($settings.ad.searchBase -and -not ([string]$user.DistinguishedName).EndsWith([string]$settings.ad.searchBase, [StringComparison]::OrdinalIgnoreCase)) {
                throw "Abgelehnt: $login liegt außerhalb von ad.searchBase."
            }
        }
    }
    if ($Task.change -in 'add', 'remove') {
        if ($Task.system -in 'ad', 'files') {
            $group = Get-ADGroup -Identity $Task.target -Properties adminCount @server
            if ($group.adminCount -eq 1 -or (Test-ProtectedSid ([string]$group.SID))) { throw "Abgelehnt: $($Task.target) ist eine geschützte Gruppe." }
        } elseif ($Task.system -eq 'entra') {
            $group = Get-MgGroup -Filter "displayName eq '$(([string]$Task.target).Replace("'", "''"))'" -Property 'id,displayName,isAssignableToRole' | Select-Object -First 1
            if (-not $group) { throw "Gruppe $($Task.target) nicht gefunden" }
            if ($group.IsAssignableToRole) { throw "Abgelehnt: $($Task.target) kann Entra-Rollen tragen und wird nicht vom Agenten geändert." }
        } elseif ($Task.system -eq 'exchange' -and @($settings.exchange.mailboxes | Where-Object { $_ }).Count -eq 0) {
            $mailbox = (([string]$Task.target) -split ':', 2)[0]
            $box = Get-EXOMailbox -Identity $mailbox -Properties RecipientTypeDetails
            if ($box.RecipientTypeDetails -ne 'SharedMailbox') { throw "Abgelehnt: $mailbox ist kein freigegebenes Postfach." }
        }
    }
}

function Invoke-Task($Task) {
    Assert-TaskShape $Task
    Assert-TaskTarget $Task
    $logins = @($Task.logins)
    if ($logins.Count -eq 0 -or -not $logins[0]) { throw 'Kein Konto der Person im Zielsystem bekannt.' }
    switch ($Task.change) {
        'disable' {
            $server = @{}
            if ($settings.ad.server) { $server.Server = $settings.ad.server }
            foreach ($login in $logins) { Disable-ADAccount -Identity $login @server; $script:Disabled++ }
            return "Konto $($logins -join ', ') gesperrt"
        }
        default {
            if ($Task.system -eq 'exchange') { Set-MailboxRight $Task.change $Task.target $logins }
            else { Set-Membership $Task.system $Task.change $Task.target $logins }
            $verb = 'entfernt aus'
            if ($Task.change -eq 'add') { $verb = 'hinzugefügt zu' }
            return "$($logins -join ', ') $verb $($Task.target)"
        }
    }
}

# Simulation: the same logic on a JSON file.
function Invoke-SimulatedTask($Data, $Task) {
    Assert-TaskShape $Task
    $logins = @($Task.logins)
    if ($Task.change -eq 'disable') {
        foreach ($account in $Data.systems.ad.accounts) { if ($logins -contains $account.login) { $account.enabled = $false } }
        $script:Disabled += $logins.Count
        return "Konto $($logins -join ', ') gesperrt (Simulation)"
    }
    if ($Task.system -eq 'exchange') {
        $mailbox, $right = $Task.target -split ':', 2
        $kept = @($Data.systems.exchange.permissions | Where-Object { -not ($_.mailbox -eq $mailbox -and $_.right -eq $right -and $logins -contains $_.login) })
        if ($Task.change -eq 'add') { foreach ($login in $logins) { $kept += [pscustomobject]@{ mailbox = $mailbox; login = $login; right = $right } } }
        $Data.systems.exchange.permissions = $kept
    } else {
        $system = 'ad'
        if ($Task.system -eq 'entra') { $system = 'entra' }
        $group = @($Data.systems.$system.groups | Where-Object { $_.name -eq $Task.target }) | Select-Object -First 1
        if (-not $group) {
            $group = [pscustomobject]@{ name = $Task.target; members = @() }
            $Data.systems.$system.groups = @($Data.systems.$system.groups) + $group
        }
        $members = @($group.members | Where-Object { $logins -notcontains $_ })
        if ($Task.change -eq 'add') { $members += $logins }
        $group.members = $members
    }
    return "$($Task.change) $($logins -join ', ') → $($Task.target) (Simulation)"
}

# ---------------------------------------------------------------- Main workflow

$simulated = $null
if ($Simulation) {
    $simulated = Get-Content -Raw -Encoding UTF8 -Path $Simulation | ConvertFrom-Json
    $snapshot = [ordered]@{ host = $env:COMPUTERNAME; systems = $simulated.systems; errors = @($errors) }
    $count = @($simulated.systems.PSObject.Properties).Count
} else {
    $systems = [ordered]@{}
    $userLogins = New-Object 'System.Collections.Generic.HashSet[string]'
    if ($settings.ad.enabled) {
        try {
            $systems.ad = Get-AdSnapshot
            foreach ($a in $systems.ad.accounts) { [void]$userLogins.Add(([string]$a.login).ToLower()) }
        } catch { $errors.Add("Active Directory: $($_.Exception.Message)") }
    }
    if ($settings.entra.enabled) {
        try { $systems.entra = Get-EntraSnapshot } catch { $errors.Add("Entra ID: $($_.Exception.Message)") }
    }
    if ($settings.files.enabled) {
        try { $systems.files = Get-FilesSnapshot $userLogins } catch { $errors.Add("Dateiserver: $($_.Exception.Message)") }
    }
    if ($settings.exchange.enabled) {
        try { $systems.exchange = Get-ExchangeSnapshot } catch { $errors.Add("Exchange: $($_.Exception.Message)") }
    }
    $snapshot = [ordered]@{ host = $env:COMPUTERNAME; systems = $systems; errors = @($errors) }
    $count = $systems.Count
}

if ($count -eq 0) {
    throw "Nichts eingelesen: $($errors -join '; ')"
}
$result = Invoke-Pakt 'POST' '/api/agent/snapshot' $snapshot
Write-Log ("Momentaufnahme gemeldet: {0}, {1} Konten, {2} zugeordnet, {3} Abweichungen" -f ($result.systems -join ', '), $result.accounts, $result.matched, $result.drifts)
foreach ($e in $errors) { Write-Log "Fehler: $e" }

if ($NurLesen) { return }

# Windows PowerShell outputs a JSON list as a single object; ForEach-Object unpacks it.
$tasks = @(Invoke-Pakt 'GET' '/api/agent/tasks' $null | ForEach-Object { $_ })
if ($tasks.Count -eq 0) { Write-Log 'Keine Aufgaben.'; return }
if (-not $simulated -and @($tasks | Where-Object { $_.system -eq 'exchange' }).Count -gt 0) { Connect-Exchange }
if (-not $simulated -and @($tasks | Where-Object { $_.system -eq 'entra' }).Count -gt 0) {
    Import-Module Microsoft.Graph.Users, Microsoft.Graph.Groups
    Connect-MgGraph -TenantId $settings.entra.tenantId -ClientId $settings.entra.clientId -CertificateThumbprint $settings.entra.certificateThumbprint -NoWelcome | Out-Null
}
foreach ($task in $tasks) {
    try {
        if ($simulated) { $message = Invoke-SimulatedTask $simulated $task } else { $message = Invoke-Task $task }
        Invoke-Pakt 'POST' "/api/agent/tasks/$($task.id)" @{ ok = $true; message = $message } | Out-Null
        Write-Log "Aufgabe $($task.id) umgesetzt: $message"
    } catch {
        $why = $_.Exception.Message
        if ($why.StartsWith('ZURUECKGESTELLT:')) {
            Write-Log "Aufgabe $($task.id) zurückgestellt: $($why.Substring(16).Trim())"
            continue
        }
        Invoke-Pakt 'POST' "/api/agent/tasks/$($task.id)" @{ ok = $false; message = $why } | Out-Null
        Write-Log "Aufgabe $($task.id) fehlgeschlagen: $why"
    }
}
if ($simulated) {
    [IO.File]::WriteAllText((Resolve-Path $Simulation).Path, ($simulated | ConvertTo-Json -Depth 12), (New-Object Text.UTF8Encoding $false))
}
