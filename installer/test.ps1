# Installs stakeout-setup.exe silently, checks the result and uninstalls it again.
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\stakeout'
$menu = 'HKCU:\Software\Classes\Directory\shell\stakeout\command'

function Get-RawPath { (Get-Item 'HKCU:\Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames') }
function Assert($condition, $message) { if (-not $condition) { throw $message } }
function Invoke-Setup($file) {
    $process = Start-Process $file '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
    Assert ($process.ExitCode -eq 0) "$file exited with $($process.ExitCode)"
}

$before = Get-RawPath
$version = (Select-String '^version = "(.+)"' Cargo.toml).Matches[0].Groups[1].Value

# Installing twice must not add a second PATH entry.
Invoke-Setup .\stakeout-setup.exe
Invoke-Setup .\stakeout-setup.exe
Assert ((& "$dir\stakeout.exe" --version) -eq "stakeout $version") 'Wrong version installed'
Assert (@((Get-RawPath) -split ';' -eq $dir).Count -eq 1) 'PATH is wrong after the installation'
Assert ((Get-ItemPropertyValue $menu '(default)') -eq "`"$dir\stakeout.exe`" `"%1\.`"") 'Context menu is wrong'

Invoke-Setup "$dir\unins000.exe"
for ($i = 0; (Test-Path "$dir\stakeout.exe") -and $i -lt 20; $i++) { Start-Sleep 1 }
Start-Sleep 2
Assert (-not (Test-Path "$dir\stakeout.exe")) 'stakeout.exe was left behind'
Assert (-not (Test-Path $menu)) 'Context menu was left behind'
Assert ((Get-RawPath).Trim(';') -eq $before.Trim(';')) 'PATH was not restored'
Write-Host 'Setup works'
