<#
.SYNOPSIS
    Richtet die SharePoint-Site für Gesprächsaufzeichnungen des Teams-SBC ein.

.DESCRIPTION
    - legt die Site an (falls nötig), Standard: /sites/app-callrecording
    - legt die Bibliothek «Aufzeichnungen» mit den Metadaten-Spalten an
    - unterbricht die Vererbung der Bibliothek: nur Site-Besitzer sehen alle Aufnahmen,
      Teams-Benutzer erhalten Leserecht auf ihre eigenen Aufnahmen durch den SBC
    - gibt der App-Registrierung des SBC Vollzugriff auf genau diese Site (Sites.Selected)

    Läuft mit PowerShell 7 unter Windows, macOS und Linux.
    Voraussetzung: Modul PnP.PowerShell (Install-Module PnP.PowerShell -Scope CurrentUser)
    und eine eigene App-Registrierung für PnP (-PnPClientId), siehe
    https://pnp.github.io/powershell/articles/registerapplication.html

.EXAMPLE
    ./sharepoint-setup.ps1 -Tenant firma -SbcAppId 00000000-0000-0000-0000-000000000000 `
        -PnPClientId 11111111-1111-1111-1111-111111111111 -Owner admin@firma.ch
#>
[CmdletBinding(SupportsShouldProcess)]
param(
    # Tenant-Name ohne .sharepoint.com (z. B. «firma» für firma.sharepoint.com)
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9-]+$')][string]$Tenant,
    # Client-ID der App-Registrierung des SBC (dieselbe wie für die Weboberfläche)
    [Parameter(Mandatory)][guid]$SbcAppId,
    # Client-ID der eigenen PnP-App-Registrierung für die interaktive Anmeldung
    [Parameter(Mandatory)][guid]$PnPClientId,
    # Besitzer der Site (UPN)
    [Parameter(Mandatory)][string]$Owner,
    [string]$SitePath = '/sites/app-callrecording',
    # App-Berechtigung (Sites.Selected) nicht hier setzen, z. B. weil sie per Graph erteilt wurde
    [switch]$SkipAppPermission,
    [string]$Title = 'Gesprächsaufzeichnung'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not (Get-Module -ListAvailable -Name PnP.PowerShell)) {
    throw 'Modul PnP.PowerShell fehlt: Install-Module PnP.PowerShell -Scope CurrentUser'
}
Import-Module PnP.PowerShell

$adminUrl = "https://$Tenant-admin.sharepoint.com"
$siteUrl = "https://$Tenant.sharepoint.com$SitePath"
$library = 'Aufzeichnungen'

Write-Host "Anmelden an $adminUrl …"
Connect-PnPOnline -Url $adminUrl -Interactive -ClientId $PnPClientId

# 1. Site
$site = Get-PnPTenantSite -Identity $siteUrl -ErrorAction SilentlyContinue
if (-not $site) {
    if ($PSCmdlet.ShouldProcess($siteUrl, 'Site anlegen')) {
        Write-Host "Lege Site $siteUrl an …"
        New-PnPSite -Type TeamSiteWithoutMicrosoft365Group -Title $Title -Url $siteUrl -Owner $Owner -Lcid 1031 -Wait | Out-Null
    }
} else {
    Write-Host "Site $siteUrl besteht bereits."
}

# 2. Zugriff der SBC-App auf genau diese Site (Sites.Selected)
if (-not $SkipAppPermission) {
    try {
        $existing = Get-PnPAzureADAppSitePermission -Site $siteUrl | Where-Object { $_.Apps.Id -contains $SbcAppId.ToString() }
        if (-not $existing) {
            if ($PSCmdlet.ShouldProcess($siteUrl, "Vollzugriff für App $SbcAppId")) {
                $perm = Grant-PnPAzureADAppSitePermission -AppId $SbcAppId -DisplayName 'Teams SBC' -Site $siteUrl -Permissions Write
                # Vollzugriff ist nötig, damit der SBC Leserechte auf einzelne Aufnahmen vergeben kann
                Set-PnPAzureADAppSitePermission -Site $siteUrl -PermissionId $perm.Id -Permissions FullControl | Out-Null
                Write-Host 'App-Berechtigung (Vollzugriff auf diese Site) erteilt.'
            }
        } else {
            Write-Host 'App-Berechtigung besteht bereits.'
        }
    } catch {
        Write-Warning "App-Berechtigung konnte nicht gesetzt werden: $($_.Exception.Message)"
        Write-Warning 'Der PnP-App fehlt meist die delegierte Graph-Berechtigung Sites.FullControl.All.'
        Write-Warning 'Berechtigung per Graph erteilen (siehe README) und das Script mit -SkipAppPermission erneut starten.'
        throw
    }
}

# 3. Bibliothek und Spalten
Connect-PnPOnline -Url $siteUrl -Interactive -ClientId $PnPClientId
$list = Get-PnPList -Identity $library -ErrorAction SilentlyContinue
if (-not $list) {
    if ($PSCmdlet.ShouldProcess($library, 'Bibliothek anlegen')) {
        $list = New-PnPList -Title $library -Template DocumentLibrary -OnQuickLaunch
    }
}

$fields = @(
    @{ Name = 'Beginn';        Display = 'Beginn';          Type = 'DateTime' }
    @{ Name = 'Richtung';      Display = 'Richtung';        Type = 'Text' }
    @{ Name = 'Von';           Display = 'Von';             Type = 'Text' }
    @{ Name = 'Nach';          Display = 'Nach';            Type = 'Text' }
    @{ Name = 'Dauer';         Display = 'Dauer (s)';       Type = 'Number' }
    @{ Name = 'TeamsNummer';   Display = 'Teams-Nummer';    Type = 'Text' }
    @{ Name = 'TeamsBenutzer'; Display = 'Teams-Benutzer';  Type = 'Text' }
    @{ Name = 'TeamsName';     Display = 'Name';            Type = 'Text' }
    @{ Name = 'Knoten';        Display = 'Knoten';          Type = 'Text' }
    @{ Name = 'GespraechsId';  Display = 'Gesprächs-ID';    Type = 'Text' }
)
foreach ($f in $fields) {
    if (-not (Get-PnPField -List $library -Identity $f.Name -ErrorAction SilentlyContinue)) {
        if ($PSCmdlet.ShouldProcess($f.Name, 'Spalte anlegen')) {
            Add-PnPField -List $library -InternalName $f.Name -DisplayName $f.Display -Type $f.Type -AddToDefaultView | Out-Null
            Write-Host "Spalte $($f.Display) angelegt."
        }
    }
}

# 4. Nur Besitzer sehen die ganze Bibliothek; Teams-Benutzer erhalten Rechte pro Aufnahme
if ($PSCmdlet.ShouldProcess($library, 'Vererbung unterbrechen (nur Besitzer)')) {
    Set-PnPList -Identity $library -BreakRoleInheritance -CopyRoleAssignments:$false -ClearSubscopes | Out-Null
    $owners = Get-PnPGroup -AssociatedOwnerGroup
    # Rolle über den Typ suchen, der Name ist sprachabhängig (z. B. «Vollzugriff»)
    $full = Get-PnPRoleDefinition | Where-Object { $_.RoleTypeKind -eq 'Administrator' } | Select-Object -First 1
    Set-PnPListPermission -Identity $library -Group $owners -AddRole $full.Name
    Write-Host 'Bibliothek: nur Site-Besitzer haben Zugriff auf alle Aufnahmen.'
}

Write-Host ''
Write-Host 'Fertig. Nächste Schritte:'
Write-Host "  1. In der Weboberfläche des SBC «Ablage in SharePoint» auf $siteUrl setzen."
Write-Host '  2. In der App-Registrierung des SBC die Anwendungsberechtigungen Sites.Selected,'
Write-Host '     TeamsTelephoneNumber.Read.All, User.Read.All (und für die Gruppe GroupMember.Read.All)'
Write-Host '     hinzufügen und die Administratorzustimmung erteilen.'
Write-Host '  3. Optional: Aufbewahrungsrichtlinie (z. B. Löschen nach 90 Tagen) auf die Site anwenden.'
