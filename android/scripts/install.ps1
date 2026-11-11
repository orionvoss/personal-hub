param([string]$BuildRoot = 'F:\work\PersonalHubAndroid', [int]$ServicePort = 3391)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1" -BuildRoot $BuildRoot
$serial = 'emulator-5580'
$name = (& adb.exe -s $serial emu avd name | Select-Object -First 1)
if ($name.Trim() -ne 'PersonalHub_API_36') { throw 'Dedicated Personal Hub emulator is not running' }
if ((& adb.exe -s $serial shell getprop sys.boot_completed).Trim() -ne '1') { throw 'Emulator is not booted' }
& adb.exe -s $serial shell wm size 1080x2340
& adb.exe -s $serial shell wm density 443
& adb.exe -s $serial reverse "tcp:$ServicePort" "tcp:$ServicePort"
foreach ($scope in @('time','finance','material','mail','vault')) {
    $apk = "$script:PhubBuildRoot\source\$scope\build\outputs\apk\debug\$scope-debug.apk"
    if (!(Test-Path -LiteralPath $apk)) { throw "Build missing: $scope" }
    & adb.exe -s $serial install -r $apk
    if ($LASTEXITCODE -ne 0) { throw "Install failed: $scope" }
}
