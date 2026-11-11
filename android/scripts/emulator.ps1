param([string]$BuildRoot = 'F:\work\PersonalHubAndroid', [string]$Name = 'PersonalHub_API_36', [switch]$ShowWindow)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1" -BuildRoot $BuildRoot
if ($Name -ne 'PersonalHub_API_36') { throw 'Only the dedicated Personal Hub AVD is managed here' }
if (!(Test-Path -LiteralPath "$env:ANDROID_AVD_HOME\$Name.ini")) {
    'no' | & "$env:ANDROID_HOME\cmdline-tools\latest\bin\avdmanager.bat" create avd --name $Name --package 'system-images;android-36;default;x86_64' --device pixel --path "$env:ANDROID_AVD_HOME\$Name.avd"
    if ($LASTEXITCODE -ne 0) { throw 'AVD creation failed' }
}
# Never wipe or operate the AccountingApp AVD.
$arguments = @('-avd', $Name, '-port', '5580', '-no-audio', '-no-snapshot', '-memory', '2048', '-gpu', 'auto')
if (!$ShowWindow) { $arguments += '-no-window' }
Start-Process -FilePath "$env:ANDROID_HOME\emulator\emulator.exe" -ArgumentList $arguments -WindowStyle Hidden -RedirectStandardOutput "$env:TEMP\emulator-out.log" -RedirectStandardError "$env:TEMP\emulator-error.log"
Write-Output 'Started dedicated emulator-5580; check sys.boot_completed before installing.'
