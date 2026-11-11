param(
    [Parameter(Mandatory=$true)][string]$FixtureKeyFile,
    [string]$BuildRoot = 'F:\work\PersonalHubAndroid'
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1" -BuildRoot $BuildRoot
$serial = 'emulator-5580'
if ((& adb.exe -s $serial emu avd name | Select-Object -First 1).Trim() -ne 'PersonalHub_API_36') { throw 'Dedicated emulator required' }
# Requires the already authenticated synthetic material installation with no active local draft.
& adb.exe -s $serial reverse --remove tcp:3391
if ($LASTEXITCODE -ne 0) { throw 'Unable to disconnect the owned fixture route' }
try {
    & "$PSScriptRoot\verify-device.ps1" -Module material -Class 'dev.personalhub.material.OfflineLifecycleTest#prepareOfflineDraftAndBackground' -FixtureKeyFile $FixtureKeyFile -BuildRoot $BuildRoot
} finally {
    & adb.exe -s $serial reverse tcp:3391 tcp:3391
}
& adb.exe -s $serial shell am force-stop dev.personalhub.material
& "$PSScriptRoot\verify-device.ps1" -Module material -Class 'dev.personalhub.material.OfflineLifecycleTest#restoreAfterProcessTermination' -FixtureKeyFile $FixtureKeyFile -BuildRoot $BuildRoot
