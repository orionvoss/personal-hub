param(
    [Parameter(Mandatory=$true)][string]$FixtureKeyFile,
    [string]$BuildRoot = 'F:\work\PersonalHubAndroid',
    [ValidateRange(1024,65535)][int]$ServicePort = 3391
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1" -BuildRoot $BuildRoot
$serial = 'emulator-5580'
if ((& adb.exe -s $serial emu avd name | Select-Object -First 1).Trim() -ne 'PersonalHub_API_36') { throw 'Dedicated emulator required' }
$origin = "http://127.0.0.1:$ServicePort"
$fixture = 'mail-lifecycle-' + [Guid]::NewGuid().ToString('N')
& "$PSScriptRoot\verify-device.ps1" -Module mail -Class 'dev.personalhub.mail.MailLifecycleUiTest#prepareLocalDraft' -FixtureKeyFile $FixtureKeyFile -BuildRoot $BuildRoot -Origin $origin -FixtureId $fixture
try {
    & adb.exe -s $serial reverse --remove "tcp:$ServicePort"
    if ($LASTEXITCODE -ne 0) { throw 'Could not cut the isolated fixture connection' }
    & "$PSScriptRoot\verify-device.ps1" -Module mail -Class 'dev.personalhub.mail.MailLifecycleUiTest#editOfflineAcrossBackgroundAndRecreation' -FixtureKeyFile $FixtureKeyFile -BuildRoot $BuildRoot -Origin $origin -FixtureId $fixture
    & adb.exe -s $serial shell am force-stop dev.personalhub.mail
    if ($LASTEXITCODE -ne 0) { throw 'Could not stop the dedicated mail App' }
} finally {
    & adb.exe -s $serial reverse "tcp:$ServicePort" "tcp:$ServicePort"
}
& "$PSScriptRoot\verify-device.ps1" -Module mail -Class 'dev.personalhub.mail.MailLifecycleUiTest#retainedAfterActualProcessDeathWithoutSending' -FixtureKeyFile $FixtureKeyFile -BuildRoot $BuildRoot -Origin $origin -FixtureId $fixture
