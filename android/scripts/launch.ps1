param(
    [ValidateSet('time','finance','material','mail','vault')][string]$Module = 'time',
    [string]$BuildRoot = 'F:\work\PersonalHubAndroid'
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1" -BuildRoot $BuildRoot
$serial = 'emulator-5580'
if ((& adb.exe -s $serial emu avd name | Select-Object -First 1).Trim() -ne 'PersonalHub_API_36') { throw 'Dedicated emulator required' }
& adb.exe -s $serial shell am start -W -n "dev.personalhub.$Module/.MainActivity"
if ($LASTEXITCODE -ne 0) { throw 'Application launch failed' }
