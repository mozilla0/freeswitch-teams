<#
.SYNOPSIS
    Legt die App-Registrierung für die Weboberfläche des Teams-SBC in Entra ID an (oder aktualisiert sie).

.DESCRIPTION
    - Umleitungs-URIs <PublicUrl>/auth/callback und <PublicUrl>/login
    - API-Scope «access» (api://<client-id>/access) mit Administratorzustimmung
    - App-Rollen SBC.Admin und SBC.Reader, «Zuweisung erforderlich» aktiviert
    - Zertifikat aus secrets/cert.pem als einzige Anmeldeinformation – kein Client-Secret
    - App-Logo aus assets/entra-app-logo.png
    - Optional: Benutzer oder Gruppen den Rollen zuweisen

    Voraussetzungen: PowerShell 7, Modul Microsoft.Graph (Install-Module Microsoft.Graph -Scope CurrentUser),
    Rolle «Anwendungsadministrator» oder «Cloudanwendungsadministrator».

.EXAMPLE
    ./entra-app.ps1 -PublicUrl https://sbc-admin.example.ch -CertPath ../secrets/cert.pem -AdminUpn anna@example.ch
#>
[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^https://')]
    [string]$PublicUrl,

    [Parameter(Mandatory)]
    [string]$CertPath,

    [string]$DisplayName = 'Teams-SBC',

    [string]$LogoPath = (Join-Path $PSScriptRoot '../assets/entra-app-logo.png'),

    # Benutzer (UPN) oder Gruppen (Objekt-ID) für die Rollen
    [string[]]$AdminUpn = @(),
    [string[]]$ReaderUpn = @(),
    [string[]]$AdminGroupId = @(),
    [string[]]$ReaderGroupId = @(),

    # Vorhandene Zertifikate der App durch das neue ersetzen (sonst nur ergänzen, wenn möglich)
    [switch]$ReplaceCertificates
)

$ErrorActionPreference = 'Stop'
$PublicUrl = $PublicUrl.TrimEnd('/')

foreach ($m in 'Microsoft.Graph.Authentication', 'Microsoft.Graph.Applications') {
    if (-not (Get-Module -ListAvailable -Name $m)) {
        throw "Modul $m fehlt. Installieren mit: Install-Module Microsoft.Graph -Scope CurrentUser"
    }
}
Import-Module Microsoft.Graph.Authentication, Microsoft.Graph.Applications

Connect-MgGraph -Scopes 'Application.ReadWrite.All', 'AppRoleAssignment.ReadWrite.All', 'DelegatedPermissionGrant.ReadWrite.All', 'User.Read.All' -NoWelcome | Out-Null
$tenantId = (Get-MgContext).TenantId

# --- Zertifikat -----------------------------------------------------------
$cert = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new((Resolve-Path $CertPath).Path)
if ($cert.HasPrivateKey) { throw "Die Datei enthält einen privaten Schlüssel. Nur secrets/cert.pem (öffentlicher Teil) verwenden." }
Write-Host "Zertifikat: $($cert.Subject), gültig bis $($cert.NotAfter.ToString('dd.MM.yyyy')), SHA-1 $($cert.Thumbprint)"
$keyCredential = @{
    Type        = 'AsymmetricX509Cert'
    Usage       = 'Verify'
    Key         = $cert.RawData
    DisplayName = $cert.Subject
}

# --- Rollen und Scope -----------------------------------------------------
$app = Get-MgApplication -Filter "displayName eq '$DisplayName'" | Select-Object -First 1

function Get-OrNewId($existing, $value) {
    $hit = $existing | Where-Object { $_.Value -eq $value } | Select-Object -First 1
    if ($hit) { return $hit.Id } else { return [guid]::NewGuid().ToString() }
}

$existingRoles = if ($app) { $app.AppRoles } else { @() }
$adminRoleId = Get-OrNewId $existingRoles 'SBC.Admin'
$readerRoleId = Get-OrNewId $existingRoles 'SBC.Reader'
$appRoles = @(
    @{ Id = $adminRoleId; Value = 'SBC.Admin'; DisplayName = 'SBC-Administrator'; Description = 'Darf den SBC verwalten (Einstellungen, Aktionen, Gespräche beenden).'; AllowedMemberTypes = @('User'); IsEnabled = $true },
    @{ Id = $readerRoleId; Value = 'SBC.Reader'; DisplayName = 'SBC-Leser'; Description = 'Darf Status, Gespräche und Log ansehen.'; AllowedMemberTypes = @('User'); IsEnabled = $true }
)

$existingScopes = if ($app) { $app.Api.Oauth2PermissionScopes } else { @() }
$scopeId = Get-OrNewId $existingScopes 'access'
$api = @{
    Oauth2PermissionScopes = @(@{
        Id = $scopeId; Value = 'access'; Type = 'User'; IsEnabled = $true
        AdminConsentDisplayName = 'Teams-SBC verwenden'; AdminConsentDescription = 'Anmeldung an der Weboberfläche des Teams-SBC.'
        UserConsentDisplayName = 'Teams-SBC verwenden'; UserConsentDescription = 'Anmeldung an der Weboberfläche des Teams-SBC.'
    })
}

$graphAppId = '00000003-0000-0000-c000-000000000000'
$web = @{
    RedirectUris = @("$PublicUrl/auth/callback", "$PublicUrl/login")
    LogoutUrl    = "$PublicUrl/login"
    ImplicitGrantSettings = @{ EnableIdTokenIssuance = $false; EnableAccessTokenIssuance = $false }
}

# --- App anlegen oder aktualisieren --------------------------------------
if (-not $app) {
    if ($PSCmdlet.ShouldProcess($DisplayName, 'App-Registrierung anlegen')) {
        $app = New-MgApplication -DisplayName $DisplayName -SignInAudience 'AzureADMyOrg' -Web $web `
            -AppRoles $appRoles -Api $api -KeyCredentials @($keyCredential)
        Write-Host "App-Registrierung angelegt: $($app.AppId)" -ForegroundColor Green
    }
} else {
    if ($app.PasswordCredentials.Count -gt 0) {
        Write-Warning "Die App hat Client-Secrets. Diese werden nicht verwendet und sollten gelöscht werden (README «Von Client-Geheimnis auf Zertifikat»)."
    }
    # Scope und Rollen müssen vor Änderungen deaktiviert sein, wenn sich IDs ändern – hier bleiben die IDs gleich
    $update = @{ Web = $web; AppRoles = $appRoles; Api = $api }
    $known = $app.KeyCredentials | Where-Object { [Convert]::ToBase64String($_.CustomKeyIdentifier) -eq [Convert]::ToBase64String($cert.GetCertHash()) }
    if ($ReplaceCertificates) {
        $update.KeyCredentials = @($keyCredential)
    } elseif (-not $known) {
        if ($app.KeyCredentials.Count -eq 0) {
            $update.KeyCredentials = @($keyCredential)
        } else {
            Write-Warning "Die App hat bereits Zertifikate. Das neue Zertifikat im Portal hochladen («Zertifikate & Geheimnisse») oder -ReplaceCertificates verwenden."
        }
    }
    if ($PSCmdlet.ShouldProcess($DisplayName, 'App-Registrierung aktualisieren')) {
        Update-MgApplication -ApplicationId $app.Id @update
        Write-Host "App-Registrierung aktualisiert: $($app.AppId)" -ForegroundColor Green
    }
}

# Application ID URI und Berechtigungen (eigener Scope «access», openid, profile)
$requiredAccess = @(
    @{ ResourceAppId = $app.AppId; ResourceAccess = @(@{ Id = $scopeId; Type = 'Scope' }) },
    @{ ResourceAppId = $graphAppId; ResourceAccess = @(
        @{ Id = '37f7f235-527c-4136-accd-4a02d197296e'; Type = 'Scope' },  # openid
        @{ Id = '14dad69e-099b-42c9-810b-d002981feec1'; Type = 'Scope' }   # profile
    ) }
)
Update-MgApplication -ApplicationId $app.Id -IdentifierUris @("api://$($app.AppId)") -RequiredResourceAccess $requiredAccess

if (Test-Path $LogoPath) {
    Set-MgApplicationLogo -ApplicationId $app.Id -InFile (Resolve-Path $LogoPath).Path -ContentType 'image/png'
}

# --- Dienstprinzipal, Zuweisung erforderlich, Zustimmung ------------------
$sp = Get-MgServicePrincipal -Filter "appId eq '$($app.AppId)'" | Select-Object -First 1
if (-not $sp) {
    $sp = New-MgServicePrincipal -AppId $app.AppId -AppRoleAssignmentRequired:$true -Tags @('WindowsAzureActiveDirectoryIntegratedApp')
} else {
    Update-MgServicePrincipal -ServicePrincipalId $sp.Id -AppRoleAssignmentRequired:$true
}

function Grant-Consent($clientSpId, $resourceSpId, $scope) {
    $grant = Get-MgOauth2PermissionGrant -Filter "clientId eq '$clientSpId' and resourceId eq '$resourceSpId' and consentType eq 'AllPrincipals'" | Select-Object -First 1
    if ($grant) {
        Update-MgOauth2PermissionGrant -OAuth2PermissionGrantId $grant.Id -Scope $scope
    } else {
        New-MgOauth2PermissionGrant -ClientId $clientSpId -ConsentType 'AllPrincipals' -ResourceId $resourceSpId -Scope $scope | Out-Null
    }
}
$graphSp = Get-MgServicePrincipal -Filter "appId eq '$graphAppId'"
Grant-Consent $sp.Id $sp.Id 'access'
Grant-Consent $sp.Id $graphSp.Id 'openid profile'
Write-Host "Administratorzustimmung erteilt." -ForegroundColor Green

# --- Rollen zuweisen ------------------------------------------------------
function Assign($principalId, $roleId) {
    $exists = Get-MgServicePrincipalAppRoleAssignedTo -ServicePrincipalId $sp.Id -All |
        Where-Object { $_.PrincipalId -eq $principalId -and $_.AppRoleId -eq $roleId }
    if (-not $exists) {
        New-MgServicePrincipalAppRoleAssignedTo -ServicePrincipalId $sp.Id -PrincipalId $principalId -ResourceId $sp.Id -AppRoleId $roleId | Out-Null
    }
}
foreach ($u in $AdminUpn) { Assign (Get-MgUser -UserId $u).Id $adminRoleId; Write-Host "SBC.Admin → $u" }
foreach ($u in $ReaderUpn) { Assign (Get-MgUser -UserId $u).Id $readerRoleId; Write-Host "SBC.Reader → $u" }
foreach ($g in $AdminGroupId) { Assign $g $adminRoleId; Write-Host "SBC.Admin → Gruppe $g" }
foreach ($g in $ReaderGroupId) { Assign $g $readerRoleId; Write-Host "SBC.Reader → Gruppe $g" }

Write-Host ""
Write-Host "In die .env eintragen:" -ForegroundColor Cyan
Write-Host "ENTRA_TENANT_ID=$tenantId"
Write-Host "ENTRA_CLIENT_ID=$($app.AppId)"
Write-Host "GUI_PUBLIC_URL=$PublicUrl"
Write-Host ""
Write-Host "Empfehlung: Conditional-Access-Richtlinie mit MFA für die App «$DisplayName». Die Weboberfläche lehnt Anmeldungen ohne MFA ohnehin ab." -ForegroundColor Yellow
