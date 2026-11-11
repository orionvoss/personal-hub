param(
    [ValidateSet('time','finance','material','mail','vault','shared')][string]$Module,
    [Parameter(Mandatory=$true)][string]$FixtureKeyFile,
    [string]$Class = '',
    [string]$BuildRoot = 'F:\work\PersonalHubAndroid',
    [string]$Origin = 'http://127.0.0.1:3391',
    [switch]$MailUnknown,
    [switch]$Reattach,
    [ValidatePattern('^[A-Za-z0-9_-]{1,128}$')][string]$MailAccountId = '',
    [ValidatePattern('^[A-Za-z0-9_-]{1,64}$')][string]$FixtureId = '',
    [ValidateRange(1024,65535)][int]$ProxyPort = 34992
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1" -BuildRoot $BuildRoot
if ($Origin -notmatch '^http://127\.0\.0\.1:[0-9]+$') { throw 'Device acceptance requires an isolated loopback fixture' }
$key = (Get-Content -LiteralPath $FixtureKeyFile -Raw).Trim()
if ($key -notmatch '^phubk1_[0-9a-f]{64}$') { throw 'Invalid fixture key file' }
$serial = 'emulator-5580'
if ((& adb.exe -s $serial emu avd name | Select-Object -First 1).Trim() -ne 'PersonalHub_API_36') { throw 'Dedicated emulator required' }
$artifactRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\verification'))
New-Item -ItemType Directory -Path $artifactRoot -Force | Out-Null
$apk = "$script:PhubBuildRoot\source\$Module\build\outputs\apk\androidTest\debug\$Module-debug-androidTest.apk"
& adb.exe -s $serial install -r $apk
if ($LASTEXITCODE -ne 0) { throw 'Test APK installation failed' }
$arguments = @('-s',$serial,'shell','am','instrument','-w','-r','-e','hubOrigin',$Origin,'-e','hubAccessKey',$key)
if ($Class) { $arguments += @('-e','class',$Class) }
if ($MailUnknown) { $arguments += @('-e','hubMailUnknown','true') }
if ($Reattach) { $arguments += @('-e','hubReattach','true') }
if ($MailAccountId) { $arguments += @('-e','hubMailAccountId',$MailAccountId) }
if ($FixtureId) { $arguments += @('-e','hubFixtureId',$FixtureId,'-e','hubProxyPort',$ProxyPort.ToString()) }
$arguments += "dev.personalhub.$Module.test/androidx.test.runner.AndroidJUnitRunner"
$result = & adb.exe @arguments 2>&1
$scenario = if ($Class) { $Class.Split('.')[-1].Replace('#', '-') } else { 'all' }
if ($MailUnknown) { $scenario += '-unknown' }
$log = Join-Path $artifactRoot "$Module-$scenario-device.txt"
$result | Set-Content -LiteralPath $log -Encoding utf8
$result | Write-Output
$key = $null
$joined = $result -join [Environment]::NewLine
if ($joined -notmatch 'OK \([0-9]+ tests?\)' -or $joined -match 'FAILURES!!!') { throw "Device acceptance failed; see $log" }
$screenshots = Join-Path $artifactRoot "screenshots\$Module"
New-Item -ItemType Directory -Path $screenshots -Force | Out-Null
if ($Module -ne 'shared') { & adb.exe -s $serial pull "/sdcard/Android/data/dev.personalhub.$Module/files/screenshots/." $screenshots }
