#Requires -Version 7
<#
.SYNOPSIS
Installs, runs and removes Crontray in both ways that the setup program offers.

.DESCRIPTION
Changes this computer: it turns task history off and on. It needs an
administrator, and is meant for the CI runner.
#>
param([Parameter(Mandatory)] [string] $Setup)

$ErrorActionPreference = 'Stop'
$channel = 'Microsoft-Windows-TaskScheduler/Operational'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
# Nothing but what every computer has.
$env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"

function Test-History { (Get-WinEvent -ListLog $channel).IsEnabled }

function Set-History([bool] $On) {
    wevtutil set-log $channel "/enabled:$("$On".ToLower())" /quiet:true
    Assert ($LASTEXITCODE -eq 0) 'wevtutil failed'
}

function Assert([bool] $Condition, [string] $Otherwise) {
    if (-not $Condition) { throw $Otherwise }
}

function Wait-For([string] $What, [scriptblock] $Condition) {
    foreach ($attempt in 1..100) {
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 200
    }
    throw "$What did not happen"
}

function Invoke-Setup([string] $Program, [string[]] $Options) {
    $silent = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
    $ended = Start-Process $Program -ArgumentList ($silent + $Options) -Wait -PassThru
    Assert ($ended.ExitCode -eq 0) "$Program ended with $($ended.ExitCode)"
}

function Get-RunEntry { (Get-ItemProperty $run -ErrorAction SilentlyContinue).Crontray }

foreach ($mode in '/CURRENTUSER', '/ALLUSERS') {
    Write-Host "== $mode"
    Set-History $false
    if ($mode -eq '/CURRENTUSER') {
        $directory = "$env:LOCALAPPDATA\Programs\Crontray"
        $programs = [Environment]::GetFolderPath('Programs')
        Invoke-Setup $Setup $mode, '/TASKS="autostart"'
        Assert ((Get-RunEntry) -eq "`"$directory\crontray.exe`"") 'start at login is not registered'
        Assert (-not (Test-History)) 'task history was turned on without being asked'
    } else {
        $directory = "$env:ProgramFiles\Crontray"
        $programs = [Environment]::GetFolderPath('CommonPrograms')
        # As preselected, because setup runs as administrator.
        Invoke-Setup $Setup $mode
        Assert (Test-History) 'task history was not turned on'
        Assert (-not (Get-RunEntry)) 'start at login was registered'
    }
    Assert (Test-Path "$programs\Crontray.lnk") 'there is no shortcut'

    # The second launch opens the window, which needs every library.
    $app = Start-Process "$directory\crontray.exe" -PassThru
    Start-Sleep 3
    Start-Process "$directory\crontray.exe" -Wait
    Wait-For 'loading the window' {
        $app.Refresh()
        $app.Modules.ModuleName -contains 'gtk-4-1.dll'
    }
    Start-Sleep 3
    Assert (-not $app.HasExited) 'Crontray ended by itself'

    Invoke-Setup "$directory\unins000.exe"
    Assert ($app.WaitForExit(5000)) 'Crontray still runs'
    Assert ($app.ExitCode -eq 0) "Crontray ended with $($app.ExitCode)"
    Wait-For 'removing the files' { -not (Test-Path $directory) }
    Assert (-not (Get-RunEntry)) 'start at login is still registered'
    Assert (Test-Path "$env:USERPROFILE\.crontray") 'the data of the user is gone'
    # The running Crontray was elevated too.
    Assert (Test-History) 'task history was turned off'
}
Write-Host 'Both ways work.'
