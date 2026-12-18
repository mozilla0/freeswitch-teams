<#
.SYNOPSIS
    Richtet Teams Direct Routing für den FreeSWITCH-SBC ein.

.DESCRIPTION
    Legt PSTN-Gateway, PSTN-Usage, Voice Route und Voice Routing Policy an
    (bzw. aktualisiert sie). Optional werden ein Wählplan für die Schweiz erstellt
    und ein Benutzer mit Rufnummer aktiviert.
    Das Skript ist idempotent und kann mehrfach ausgeführt werden.

    Voraussetzungen:
    - PowerShell 7 (Windows, Linux oder macOS)
    - Modul MicrosoftTeams:  Install-Module MicrosoftTeams -Scope CurrentUser
    - Rolle Teams-Administrator

.EXAMPLE
    ./teams-setup.ps1 -SbcFqdn sbc.example.ch

.EXAMPLE
    ./teams-setup.ps1 -SbcFqdn sbc.example.ch -CreateDialPlan -UserUpn anna@example.ch -PhoneNumber +41441234567

.EXAMPLE
    # Hochverfügbarkeit: zwei SBCs, Teams verteilt und weicht bei Ausfall aus
    ./teams-setup.ps1 -SbcFqdn sbc1.example.ch,sbc2.example.ch
#>
[CmdletBinding(SupportsShouldProcess)]
param(
    # Ein oder mehrere SBCs (bei Hochverfügbarkeit beide)
    [Parameter(Mandatory)]
    [string[]]$SbcFqdn,

    [int]$SipSignalingPort = 5061,

    [int]$MaxConcurrentSessions = 25,

    [string]$PstnUsage = 'sip-trunk',

    [string]$VoiceRouteName = 'sip-trunk-alle',

    [string]$VoiceRoutingPolicyName = 'sip-trunk',

    # Erstellt den Wählplan «CH» (0... -> +41..., 00... -> +..., Kurznummern unverändert)
    [switch]$CreateDialPlan,

    [string]$DialPlanName = 'CH',

    # Optional: Benutzer, der Direct Routing erhalten soll
    [string]$UserUpn,

    # Optional: Rufnummer im E.164-Format, z. B. +41441234567
    [ValidatePattern('^\+[1-9]\d{6,14}$')]
    [string]$PhoneNumber
)

$ErrorActionPreference = 'Stop'

if (-not (Get-Module -ListAvailable -Name MicrosoftTeams)) {
    throw "Modul MicrosoftTeams fehlt. Installieren mit: Install-Module MicrosoftTeams -Scope CurrentUser"
}
Import-Module MicrosoftTeams

try {
    $null = Get-CsTenant -ErrorAction Stop
} catch {
    Write-Host "Anmeldung bei Microsoft Teams ..." -ForegroundColor Cyan
    Connect-MicrosoftTeams | Out-Null
}

# --- PSTN-Gateway ---------------------------------------------------------
$gwParams = @{
    SipSignalingPort      = $SipSignalingPort
    Enabled               = $true
    MediaBypass           = $false
    SendSipOptions        = $true
    ForwardCallHistory    = $true
    ForwardPai            = $false
    MaxConcurrentSessions = $MaxConcurrentSessions
}

foreach ($fqdn in $SbcFqdn) {
    $gw = Get-CsOnlinePSTNGateway -Identity $fqdn -ErrorAction SilentlyContinue
    if ($gw) {
        if ($PSCmdlet.ShouldProcess($fqdn, 'PSTN-Gateway aktualisieren')) {
            Set-CsOnlinePSTNGateway -Identity $fqdn @gwParams
            Write-Host "PSTN-Gateway $fqdn aktualisiert." -ForegroundColor Green
        }
    } else {
        if ($PSCmdlet.ShouldProcess($fqdn, 'PSTN-Gateway anlegen')) {
            New-CsOnlinePSTNGateway -Fqdn $fqdn @gwParams | Out-Null
            Write-Host "PSTN-Gateway $fqdn angelegt." -ForegroundColor Green
        }
    }
}

# --- PSTN-Usage -----------------------------------------------------------
$usages = (Get-CsOnlinePstnUsage -Identity Global).Usage
if ($usages -notcontains $PstnUsage) {
    if ($PSCmdlet.ShouldProcess($PstnUsage, 'PSTN-Usage hinzufügen')) {
        Set-CsOnlinePstnUsage -Identity Global -Usage @{ Add = $PstnUsage }
        Write-Host "PSTN-Usage $PstnUsage hinzugefügt." -ForegroundColor Green
    }
} else {
    Write-Host "PSTN-Usage $PstnUsage ist bereits vorhanden."
}

# --- Voice Route ----------------------------------------------------------
$route = Get-CsOnlineVoiceRoute -Identity $VoiceRouteName -ErrorAction SilentlyContinue
if ($route) {
    if ($PSCmdlet.ShouldProcess($VoiceRouteName, 'Voice Route aktualisieren')) {
        Set-CsOnlineVoiceRoute -Identity $VoiceRouteName -NumberPattern '.*' `
            -OnlinePstnGatewayList $SbcFqdn -OnlinePstnUsages $PstnUsage
        Write-Host "Voice Route $VoiceRouteName aktualisiert." -ForegroundColor Green
    }
} else {
    if ($PSCmdlet.ShouldProcess($VoiceRouteName, 'Voice Route anlegen')) {
        New-CsOnlineVoiceRoute -Identity $VoiceRouteName -NumberPattern '.*' -Priority 1 `
            -OnlinePstnGatewayList $SbcFqdn -OnlinePstnUsages $PstnUsage | Out-Null
        Write-Host "Voice Route $VoiceRouteName angelegt." -ForegroundColor Green
    }
}

# --- Voice Routing Policy -------------------------------------------------
$policy = Get-CsOnlineVoiceRoutingPolicy -Identity $VoiceRoutingPolicyName -ErrorAction SilentlyContinue
if ($policy) {
    if ($policy.OnlinePstnUsages -notcontains $PstnUsage -and $PSCmdlet.ShouldProcess($VoiceRoutingPolicyName, 'Voice Routing Policy ergänzen')) {
        Set-CsOnlineVoiceRoutingPolicy -Identity $VoiceRoutingPolicyName -OnlinePstnUsages @{ Add = $PstnUsage }
        Write-Host "Voice Routing Policy $VoiceRoutingPolicyName ergänzt." -ForegroundColor Green
    } else {
        Write-Host "Voice Routing Policy $VoiceRoutingPolicyName ist bereits vorhanden."
    }
} else {
    if ($PSCmdlet.ShouldProcess($VoiceRoutingPolicyName, 'Voice Routing Policy anlegen')) {
        New-CsOnlineVoiceRoutingPolicy -Identity $VoiceRoutingPolicyName -OnlinePstnUsages $PstnUsage | Out-Null
        Write-Host "Voice Routing Policy $VoiceRoutingPolicyName angelegt." -ForegroundColor Green
    }
}

# --- Wählplan Schweiz (optional) ------------------------------------------
if ($CreateDialPlan) {
    $rules = @(
        New-CsVoiceNormalizationRule -Identity "Global/$DialPlanName-Kurznummern" -Priority 0 `
            -Pattern '^(1\d{2,5})$' -Translation '$1' -InMemory
        New-CsVoiceNormalizationRule -Identity "Global/$DialPlanName-National" -Priority 1 `
            -Pattern '^0([1-9]\d{8})$' -Translation '+41$1' -InMemory
        New-CsVoiceNormalizationRule -Identity "Global/$DialPlanName-International" -Priority 2 `
            -Pattern '^00([1-9]\d{6,14})$' -Translation '+$1' -InMemory
    )
    $dp = Get-CsTenantDialPlan -Identity $DialPlanName -ErrorAction SilentlyContinue
    if ($PSCmdlet.ShouldProcess($DialPlanName, 'Wählplan anlegen/ersetzen')) {
        if ($dp) {
            Set-CsTenantDialPlan -Identity $DialPlanName -NormalizationRules $rules
            Write-Host "Wählplan $DialPlanName aktualisiert." -ForegroundColor Green
        } else {
            New-CsTenantDialPlan -Identity $DialPlanName -NormalizationRules $rules | Out-Null
            Write-Host "Wählplan $DialPlanName angelegt." -ForegroundColor Green
        }
    }
}

# --- Benutzer (optional) --------------------------------------------------
if ($UserUpn) {
    if (-not $PhoneNumber) { throw "Für -UserUpn muss auch -PhoneNumber angegeben werden." }

    if ($PSCmdlet.ShouldProcess($UserUpn, "Rufnummer $PhoneNumber zuweisen")) {
        Set-CsPhoneNumberAssignment -Identity $UserUpn -PhoneNumber $PhoneNumber -PhoneNumberType DirectRouting
        Grant-CsOnlineVoiceRoutingPolicy -Identity $UserUpn -PolicyName $VoiceRoutingPolicyName
        if ($CreateDialPlan) {
            Grant-CsTenantDialPlan -Identity $UserUpn -PolicyName $DialPlanName
        }
        Write-Host "$UserUpn hat jetzt $PhoneNumber über Direct Routing." -ForegroundColor Green
    }
}

Write-Host ""
Write-Host "Fertig. Status des SBC prüfen (kann bis 15 Minuten dauern):" -ForegroundColor Cyan
Write-Host "  Teams Admin Center > Sprache > Direct Routing"
foreach ($fqdn in $SbcFqdn) { Write-Host "  oder: Get-CsOnlinePSTNGateway -Identity $fqdn" }
