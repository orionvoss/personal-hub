param(
    [Parameter(Mandatory=$true)][string]$FixtureKeyFile,
    [Parameter(Mandatory=$true)][string]$FixtureControlPath,
    [string]$FixtureId = ('restore-' + [Guid]::NewGuid().ToString('N')),
    [string]$BuildRoot = 'F:\work\PersonalHubAndroid',
    [string]$Origin = 'http://127.0.0.1:3392',
    [string]$Serial = 'emulator-5580',
    [string]$ExpectedAvd = 'PersonalHub_API_36',
    [switch]$StopFixture
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1" -BuildRoot $BuildRoot
if ($Origin -notmatch '^http://127\.0\.0\.1:([0-9]+)$') { throw 'Dedicated loopback fixture required' }
$port = $Matches[1]
if ($FixtureControlPath -notmatch '^/tmp/personal-hub-android-recovery\.[A-Za-z0-9]{8}$') { throw 'Only an owned Android recovery fixture control directory is accepted' }
if ($FixtureId -notmatch '^[A-Za-z0-9_-]{1,64}$') { throw 'Invalid fixture identity' }
if ($ExpectedAvd -notmatch '^PersonalHub_API_(29|36)$') { throw 'Dedicated Personal Hub emulator required' }
$actualAvd = (& adb.exe -s $Serial emu avd name | Select-Object -First 1).Trim()
if ($actualAvd -ne $ExpectedAvd) { throw 'Selected emulator is not the requested isolated AVD' }
$key = (Get-Content -LiteralPath $FixtureKeyFile -Raw).Trim()
if ($key -notmatch '^phubk1_[0-9a-f]{64}$') { throw 'Invalid synthetic fixture key file' }
$controlWindows = '\\wsl$\Project' + $FixtureControlPath.Replace('/', '\')
if (!(Test-Path -LiteralPath $controlWindows -PathType Container)) { throw 'Start android-recovery-fixture.sh first' }
if (Test-Path -LiteralPath (Join-Path $controlWindows 'restored.json')) { throw 'This fixture already restored; start a fresh empty fixture' }
$artifactRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\verification'))
New-Item -ItemType Directory -Path $artifactRoot -Force | Out-Null
& adb.exe -s $Serial reverse "tcp:$port" "tcp:$port"
if ($LASTEXITCODE -ne 0) { throw 'ADB reverse failed' }
& adb.exe -s $Serial install -r "$script:PhubBuildRoot\source\shared\build\outputs\apk\androidTest\debug\shared-debug-androidTest.apk"
if ($LASTEXITCODE -ne 0) { throw 'Shared test APK installation failed' }
function Invoke-GenerationPhase([string]$Method, [string]$LogName) {
    $arguments = @('-s',$Serial,'shell','am','instrument','-w','-r','-e','hubOrigin',$Origin,'-e','hubAccessKey',$key,
        '-e','hubFixtureId',$FixtureId,'-e','hubProxyPort','34992','-e','class',"dev.personalhub.shared.GenerationRecoveryTest#$Method",
        'dev.personalhub.shared.test/androidx.test.runner.AndroidJUnitRunner')
    $result = & adb.exe @arguments 2>&1
    $result | Set-Content -LiteralPath (Join-Path $artifactRoot $LogName) -Encoding utf8
    $result | Write-Output
    $joined = $result -join [Environment]::NewLine
    if ($joined -notmatch 'OK \(1 test\)' -or $joined -match 'FAILURES!!!') { throw "Generation phase failed: $Method" }
}
try {
    Invoke-GenerationPhase 'prepareEmptyBaselineAndUnknownRequest' 'shared-generation-before-device.txt'
    & wsl.exe -d Project -- touch -- "$FixtureControlPath/restore"
    if ($LASTEXITCODE -ne 0) { throw 'Unable to signal the owned restore fixture' }
    $readyPath = Join-Path $controlWindows 'restored.json'
    $deadline = (Get-Date).AddSeconds(45)
    while (!(Test-Path -LiteralPath $readyPath)) {
        if ((Get-Date) -ge $deadline) { throw 'Normal CLI restore did not become ready' }
        Start-Sleep -Milliseconds 150
    }
    $ready = Get-Content -LiteralPath $readyPath -Raw | ConvertFrom-Json
    if (!$ready.restored -or $ready.old_generation -eq $ready.generation) { throw 'Fixture did not establish a new generation' }
    Copy-Item -LiteralPath $readyPath -Destination (Join-Path $artifactRoot 'shared-generation-server.json') -Force
    Invoke-GenerationPhase 'restoredGenerationRequiresExplicitNewIdentity' 'shared-generation-after-device.txt'
    & adb.exe -s $Serial pull '/sdcard/Android/data/dev.personalhub.shared.test/files/generation-recovery-result.json' (Join-Path $artifactRoot 'shared-generation-device.json')
    if ($LASTEXITCODE -ne 0) { throw 'Unable to collect generation evidence' }
} finally {
    $key = $null
    if ($StopFixture) { & wsl.exe -d Project -- touch -- "$FixtureControlPath/stop" }
}
